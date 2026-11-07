//! OBS 自动录制（`archive/electron-ts:src/main/obs.ts` → `obws`）。
//!
//! 传输与协议由 [`obws`] 负责：Hello (op 0) → Identify (op 1) → Identified (op 2)、
//! `StartRecord` / `StopRecord` / `GetRecordStatus` 的请求-响应对账、以及
//! v5 规范的鉴权串计算。本模块负责 TS 侧那些**策略**：非回环拒连、认证类关闭码熔断、
//! 10→60 s 指数退避 + ±15% 抖动、以及砍到三条的录像语义。
//!
//! 砍掉的状态位清单见 [`crate::integrations`] 模块头 §2。
//!
//! # 与 TS 的行为差异（真机复验项）
//!
//! 1. `obws` 0.15 默认校验 OBS Studio ≥ 30.2 与 obs-websocket ^5.5，TS 版只要是 v5 就连。
//!    为了不把老 OBS 用户挡在外面，[`connect_obs`] 显式传 `DangerousConnectConfig`
//!    跳过两处版本校验；代价是 `obws` 每次连接会打一行 "dangerous configuration is being
//!    used" 的 `warn!`。
//! 2. TS 把 `eventSubscriptions` 设成 0（一条事件都不订阅）。`obws` 在**关闭** `events`
//!    特性时同样发 `EventSubscription::NONE`，所以本包不启用 `events`。
//! 3. TS 的 `WebSocket` 是全局实现，握手超时自己拿 timer（`armHandshakeTimer`）罩住**整个**握手；
//!    `obws` 的 `ConnectConfig::connect_timeout` 只覆盖 TCP 与 WS 升级，等 Identified / GetVersion
//!    没有超时。所以本模块在外面再罩一层同值的 [`OBS_HANDSHAKE_TIMEOUT_MS`]，并让建连与停机
//!    命令一起 `select!`（[`connect_or_shutdown`]，IR-D-13）——OBS 回了 Hello 之后卡住时任务不再
//!    永远挂在连接阶段，连接期间关掉集成也能立即退出。
//! 4. **`wss://` 真走 TLS**（IR-D-14）：TS 的 `new WebSocket(url)` 按 scheme 选明文 / TLS。
//!    `obws` 开了 `tls` 特性，[`parse_obs_endpoint`] 把 scheme 记进 [`ObsEndpoint::tls`]，
//!    [`obs_connect_config`] 原样传给 `ConnectConfig::tls`：`wss` 只走 TLS（rustls + webpki
//!    根证书，证书须由公共 CA 签发、主机名匹配），TLS 握手失败按普通连接失败退避重试，
//!    **不会**改用明文 `ws://`；`ws` 照旧明文、不尝试 TLS。旧实现没开 `tls`，`wss` 地址被悄悄
//!    拼成 `ws://`，对端恰好也收明文时用户不知情地走了明文。
//!    obs-websocket 自身只提供 `ws://`，`wss://` 只对 TLS 反向代理后面的 OBS 有意义。
//!    TLS 用进程默认加密实现（aws-lc-rs），由 `run()` 启动时统一安装（IR2-J-07，见 [`crate::tls`]）。

use std::{sync::Arc, time::Duration};

use obws::{
    client::{ConnectConfig, DangerousConnectConfig},
    responses::WebSocketCloseCode,
    Client,
};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{Instant, MissedTickBehavior},
};

use super::{IntegrationError, IntegrationHost};

/* ══════════════════════════════ 常量（obs.ts 逐条对应） ══════════════════════════════ */

/// 重连退避下限（`obs.ts:50 RECONNECT_MIN_MS`）。
pub const OBS_RECONNECT_MIN_MS: u64 = 10_000;
/// 重连退避上限（`obs.ts:51 RECONNECT_MAX_MS`）。
pub const OBS_RECONNECT_MAX_MS: u64 = 60_000;
/// 握手超时（`obs.ts:55 OBS_HANDSHAKE_TIMEOUT_MS`）。
pub const OBS_HANDSHAKE_TIMEOUT_MS: u64 = 15_000;
/// 对局结束有结果时再等一会儿停录，给结算画面留时间（`obs.ts:82 OBS_STOP_DELAY_MS`）。
pub const OBS_STOP_DELAY_MS: u64 = 3_000;
/// 退出时先等 OBS 停录再真正 quit（`obs.ts:84 OBS_SETTLE_QUIT_MS`）。
pub const OBS_SETTLE_QUIT_MS: u64 = 5_500;
/// 状态页 / i18n：认证失败请检查密码（`obs.ts:39 OBS_AUTH_FAILED_I18N`）。
pub const OBS_AUTH_FAILED_I18N: &str = "status.obsAuthFailed";
/// Identify 的事件订阅掩码（`obs.ts:139 OBS_EVENT_SUBSCRIPTIONS`）。
///
/// 本应用只靠请求-响应对账录制状态，不消费任何事件，所以订阅 0。`obws` 在关闭
/// `events` 特性时自动发 `EventSubscription::NONE`，此常量留作口径记录与断言依据。
pub const OBS_EVENT_SUBSCRIPTIONS: u32 = 0;
/// OBS 默认 WebSocket 端口（`AppSettings::default().obs_url` 里的 4455）。
pub const OBS_DEFAULT_PORT: u16 = 4455;
/// 录像上下沿的判定节拍（纯本地判断，不出网）。
pub const OBS_RECONCILE_TICK: Duration = Duration::from_millis(500);
/// `GetRecordStatus` 对账节拍：刷新「他人录像」提示位，同时兼作连接健康检查。
pub const OBS_STATUS_POLL: Duration = Duration::from_secs(4);
/// 单条请求的应答超时（`obs.ts:52 REQUEST_TIMEOUT_MS`；[`OBS_SETTLE_QUIT_MS`] = 它 + 500 ms）。
///
/// obws 的请求等一个 oneshot 应答，只有接收循环退出时才清掉**已登记**的等待者。OBS 崩溃 / 被杀时
/// 对端只关 TCP、不发 WebSocket 关闭帧：此后发出的第一条请求写进套接字不报错，又登记在清单被清
/// 之后，就永远等不到应答——会话卡死在这条请求上，状态页一直「已连接」，OBS 重启后也不重连。
pub const OBS_REQUEST_TIMEOUT_MS: u64 = 5_000;

/// 任务节拍（生产恒为 [`ObsTimings::PRODUCTION`]；单测注入短值，免得一条重连用例等满 10 s 退避、
/// 4 s 对账才察觉断线）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ObsTimings {
    /// 整个握手的超时（[`OBS_HANDSHAKE_TIMEOUT_MS`]）
    handshake: Duration,
    /// 重连退避下限，毫秒（[`OBS_RECONNECT_MIN_MS`]；上限恒为 [`OBS_RECONNECT_MAX_MS`]）
    reconnect_min_ms: u64,
    /// `GetRecordStatus` 对账节拍（[`OBS_STATUS_POLL`]）
    status_poll: Duration,
    /// 单条请求的应答超时（[`OBS_REQUEST_TIMEOUT_MS`]）
    request: Duration,
}

impl ObsTimings {
    /// 生产口径：各常量原样。
    const PRODUCTION: Self = Self {
        handshake: Duration::from_millis(OBS_HANDSHAKE_TIMEOUT_MS),
        reconnect_min_ms: OBS_RECONNECT_MIN_MS,
        status_poll: OBS_STATUS_POLL,
        request: Duration::from_millis(OBS_REQUEST_TIMEOUT_MS),
    };
}

/// obs-websocket v5 的认证类关闭码（官方 protocol.md）。
///
/// 4007 NotIdentified、4008 AlreadyIdentified、4009 AuthenticationFailed。
/// 4008 / 4009 按认证类熔断（错密码 / 未配认证被踢）；4007 同属握手失败，一并停重连。
pub const OBS_CLOSE_NOT_IDENTIFIED: u16 = 4007;
/// 见 [`OBS_CLOSE_NOT_IDENTIFIED`]。
pub const OBS_CLOSE_ALREADY_IDENTIFIED: u16 = 4008;
/// 见 [`OBS_CLOSE_NOT_IDENTIFIED`]。
pub const OBS_CLOSE_AUTHENTICATION_FAILED: u16 = 4009;

/* ═══════════════════════════════════ 纯函数 ═══════════════════════════════════ */

/// 认证类关闭码不可重连；1006 等异常断开仍可重连（`obs.ts:42 obsCloseIsFatalAuth`）。
#[must_use]
pub fn obs_close_is_fatal_auth(code: Option<u16>) -> bool {
    matches!(
        code,
        Some(
            OBS_CLOSE_NOT_IDENTIFIED
                | OBS_CLOSE_ALREADY_IDENTIFIED
                | OBS_CLOSE_AUTHENTICATION_FAILED
        )
    )
}

/// 给重连延迟加 ±15% 抖动，避免多客户端同时打满（`obs.ts:57 applyReconnectJitter`）。
///
/// `rand` 取 `[0, 1)`。TS 是 `Math.round(delayMs * (0.85 + rand * 0.3))`，下限 1。
#[must_use]
pub fn apply_reconnect_jitter(delay_ms: u64, rand: f64) -> u64 {
    // delay_ms 上限 60_000，f64 可精确表示；round 后恒为正且远小于 u64::MAX
    let jittered = (delay_ms as f64 * (0.85 + rand * 0.3)).round() as u64;
    jittered.max(1)
}

/// 是否为本机 obs-websocket 地址：仅 ws/wss + 127.0.0.0/8、localhost、::1
/// （`obs.ts:66 isLoopbackObsUrl`）。
///
/// 基于密码派生的鉴权材料不应发往远端，除非调用方显式 opt-in `obsAllowRemote`。
#[must_use]
pub fn is_loopback_obs_url(raw: &str) -> bool {
    let Ok(u) = url::Url::parse(raw.trim()) else {
        return false;
    };
    if u.scheme() != "ws" && u.scheme() != "wss" {
        return false;
    }
    let Some(host) = u.host_str() else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    if host == "localhost" || host == "::1" || host == "[::1]" {
        return true;
    }
    // 127.0.0.0/8：四段十进制且首段为 127
    let mut parts = host.split('.');
    let first = parts.next();
    if first != Some("127") {
        return false;
    }
    let rest: Vec<&str> = parts.collect();
    rest.len() == 3
        && rest
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u16>().is_ok_and(|n| n <= 255))
}

/// 解析后的 OBS 端点：`obws` 的 `ConnectConfig` 只收 host + port + tls 开关。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObsEndpoint {
    /// 主机名或 IP（IPv6 带方括号，`obws` 拼 URI 时原样放进去）
    pub host: String,
    /// 端口；地址里没写时是 [`OBS_DEFAULT_PORT`]
    pub port: u16,
    /// `wss://` → `true`：只走 TLS，失败也不回落明文（IR-D-14）；`ws://` → `false`
    pub tls: bool,
}

/// `ws://host:port` / `wss://host:port` → [`ObsEndpoint`]，供 `obws::Client::connect_with_config` 使用。
///
/// TS 侧把整条 URL 交给 `new WebSocket(url)`；`obws` 只收 host + port + tls，所以这里拆一次。
/// 其余 scheme、缺 host、解析不了的地址一律 `None`（调用方回 [`IntegrationError::ObsBadUrl`]）。
///
/// 端口：
/// - `ws://` 没写端口时用 [`OBS_DEFAULT_PORT`]（obs-websocket 自己的默认值）而不是 ws 的 80；
/// - `wss://` 按 scheme 默认值 443（与 TS 的 `new WebSocket` 一致）：obs-websocket 本身不提供 TLS，
///   `wss` 端点只会是 TLS 反向代理，惯例就是 443。`url` 会把与 scheme 默认值相同的端口规范化掉
///   （`wss://h:443` 的 `port()` 是 `None`），所以这里必须用 `port_or_known_default`，否则用户
///   显式写的 `:443` 会被当成「没写」而连到 4455。
#[must_use]
pub fn parse_obs_endpoint(raw: &str) -> Option<ObsEndpoint> {
    let u = url::Url::parse(raw.trim()).ok()?;
    let (tls, port) = match u.scheme() {
        "ws" => (false, u.port().unwrap_or(OBS_DEFAULT_PORT)),
        "wss" => (true, u.port_or_known_default()?),
        _ => return None,
    };
    let host = u.host_str()?.to_owned();
    if host.is_empty() {
        return None;
    }
    Some(ObsEndpoint { host, port, tls })
}

/// Windows 上炉石进程必须在跑才允许录像；其它平台不拦
/// （`obs.ts:88 obsProcessAllowsRecording` → `hsPath.ts:229 hsProcessAllowsAction`）。
#[must_use]
pub fn obs_process_allows_recording(
    platform: crate::policy::Platform,
    hs_process_running: bool,
) -> bool {
    crate::hs_path::hs_process_allows_action(platform, hs_process_running)
}

/// `obs.ts:111 obsEffectiveInGame`。
#[must_use]
pub fn obs_effective_in_game(
    tracker_in_game: bool,
    process_allows_recording: bool,
    awaiting_fresh_game_state: bool,
) -> bool {
    tracker_in_game && process_allows_recording && !awaiting_fresh_game_state
}

/// 炉石已退出后清掉「等新对局」闩，避免残留状态误触发开录
/// （`obs.ts:118 obsShouldClearAwaitingFresh`）。
#[must_use]
pub fn obs_should_clear_awaiting_fresh(awaiting: bool, tracker_in_game: bool) -> bool {
    awaiting && !tracker_in_game
}

/// 进程探测一拍后「等新对局」闩的新值：炉石刚退出（在跑 → 不在跑）置真，其余保持
/// （`main.ts:894`：`hsProcessJustExited(wasRunning, running)` → `obsAwaitingFreshGameState = true`）。
#[must_use]
pub fn obs_awaiting_fresh_after_probe(awaiting: bool, was_running: bool, running: bool) -> bool {
    awaiting || (was_running && !running)
}

/// OBS 每拍读闩前先按 [`obs_should_clear_awaiting_fresh`] 解闩（`mainIntegrations.ts:106`），
/// 返回解闩后的值。
pub fn settle_awaiting_fresh(latch: &mut bool, tracker_in_game: bool) -> bool {
    if obs_should_clear_awaiting_fresh(*latch, tracker_in_game) {
        *latch = false;
    }
    *latch
}

/// 闩生效期间的停录一律立刻停（TS 炉石一退出就清掉延迟停录定时器并 `stopRecord()`）：
/// 延迟停录升级为立即停；已排着的延迟停录（`stop_pending`）也立刻执行。
#[must_use]
pub fn obs_escalate_on_latch(
    action: ObsRecordAction,
    awaiting: bool,
    stop_pending: bool,
) -> ObsRecordAction {
    if !awaiting {
        return action;
    }
    match action {
        ObsRecordAction::StopDelayed => ObsRecordAction::StopNow,
        ObsRecordAction::None if stop_pending => ObsRecordAction::StopNow,
        other => other,
    }
}

/// 退出时先等 OBS 停录；已 settle 过就不再拦（`obs.ts:170 obsShouldHoldQuit`）。
/// 纯判定已下沉到 `hm_domain::policy`（WP-2C W1 / P1-1），此处 `pub use`，原路径不变。
pub use hm_domain::policy::obs_should_hold_quit;

/// 录像动作（`obs.ts:81 ObsRecordAction`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObsRecordAction {
    /// 开局：`StartRecord`
    Start,
    /// 终局无结果：立刻 `StopRecord`
    StopNow,
    /// 终局有结果：延后 [`OBS_STOP_DELAY_MS`] 再 `StopRecord`
    StopDelayed,
    /// 无沿变化
    None,
}

/// `obs.ts:135 obsRecordTransition`：只认 `inGame` 的上下沿。
#[must_use]
pub fn obs_record_transition(
    last_in_game: bool,
    in_game: bool,
    has_result: bool,
) -> ObsRecordAction {
    match (last_in_game, in_game) {
        (false, true) => ObsRecordAction::Start,
        (true, false) => {
            if has_result {
                ObsRecordAction::StopDelayed
            } else {
                ObsRecordAction::StopNow
            }
        }
        _ => ObsRecordAction::None,
    }
}

/// 断线重连后按实况收敛所有权（IR-D-08）。
///
/// `owned` 是 [`run_session`] 唯一的所有权位；断线期间没法观察对端，`obs_task` 的每次
/// 重连此前都会新起一份 `run_session`，把它清零——如果 OBS 那头其实还在录（断线只是
/// WebSocket 掉线，录像本身没停），重连后第一拍会把「我们自己开的录像」误判成「他人
/// 录像」（`start_recording` 的 `!*owned` 分支），终局也不会再发 `StopRecord`（`stop_recording`
/// 的 `!*owned` 直接放行），录像就此失控地一直录到用户手动停。
///
/// 返回 `(owned, foreign_recording)`：
/// - 断线前是我们的、重连后仍在录 → 仍是我们的，不提示「他人录像」；
/// - 断线前是我们的、重连后已经不在录了（对端 / 用户手动停掉）→ 所有权作废；
/// - 断线前不是我们的 → 维持原判：在录就是他人录像，不认领。
#[must_use]
fn reconcile_after_reconnect(owned_prev: bool, active: bool) -> (bool, bool) {
    let owned = owned_prev && active;
    let foreign = active && !owned;
    (owned, foreign)
}

/// 一拍的录像动作（IR2-J-04）。
///
/// - 上下沿以 `state.last_in_game`（上一拍**已落实**的 in_game，跨重连存活）为基准：对局中断线、
///   断线期间终局，重连后第一拍照样看到 `(true, false)` 的下沿；断线期间开局同理补 `Start`；
/// - 本次连接的第一拍（`first_tick`）另补一条：本端仍拥有录像、此刻却不在对局中、又没有沿 →
///   立即停。接住随上一段连接一起丢掉的延迟停录（`stop_at` 只活在一段连接里）与发失败的 `StopRecord`；
/// - 闩生效时照旧升级为立即停（[`obs_escalate_on_latch`]）。
///
/// TS 靠 `desiredRecording` + 重连后 `reconcileRecording()` 收敛到同一结果。
#[must_use]
fn obs_tick_action(
    state: &ObsTaskState,
    in_game: bool,
    has_result: bool,
    awaiting: bool,
    stop_pending: bool,
    first_tick: bool,
) -> ObsRecordAction {
    let edge = obs_record_transition(state.last_in_game, in_game, has_result);
    let edge = if first_tick && edge == ObsRecordAction::None && state.owned && !in_game {
        ObsRecordAction::StopNow
    } else {
        edge
    };
    obs_escalate_on_latch(edge, awaiting, stop_pending)
}

/* ═════════════════════════════════ 配置与状态 ═════════════════════════════════ */

/// `obs.ts:100 obsClientConfigFromSettings` 的产物。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObsConfig {
    /// 对局自动联动 OBS 录制
    pub enabled: bool,
    /// OBS WebSocket 地址
    pub url: String,
    /// OBS WebSocket 密码（可空）
    pub password: String,
    /// 允许连接非本机地址（A-18，默认 false）
    pub allow_remote: bool,
}

impl ObsConfig {
    /// 从 `AppSettings` 取四个 obs* 键。空 URL 回落到出厂默认（TS `configure` 同语义）。
    #[must_use]
    pub fn from_settings(s: &hm_core::types::AppSettings) -> Self {
        let url = s.obs_url.trim();
        Self {
            enabled: s.obs_enabled,
            url: if url.is_empty() {
                "ws://127.0.0.1:4455".to_owned()
            } else {
                url.to_owned()
            },
            password: s.obs_password.clone(),
            allow_remote: s.obs_allow_remote,
        }
    }
}

/// 认证失败的两种成因（`obs.ts:27 ObsAuthError`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObsAuthError {
    /// 服务端要求认证但本端没配密码
    AuthRequired,
    /// 密码不对 / 被 4007-4009 踢下线
    AuthFailed,
}

/// 广播给 `AppState.hs` 的 OBS 状态。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObsStatus {
    /// `hs.obsConnected`
    pub connected: bool,
    /// `hs.obsForeignRecording`：OBS 端有录像但不是本应用开的（P3-28）
    pub foreign_recording: bool,
    /// `hs.obsAuthError`：认证熔断原因
    pub auth_error: Option<ObsAuthError>,
    /// `hs.obsRemoteBlocked`：非本机地址且未 opt-in 而被拒连（A-18）
    pub remote_blocked: bool,
}

/* ═════════════════════════════════ 运行期 ═════════════════════════════════ */

/// 连接目标：端点 + 密码。`allow_remote` 只是 [`ObsIntegration::start`] 的放行判定，不进任务。
#[derive(Debug, Clone, PartialEq, Eq)]
struct ObsTarget {
    endpoint: ObsEndpoint,
    password: String,
}

/// 发给 OBS 任务的命令。
#[derive(Debug)]
enum ObsCmd {
    /// 优雅停机：本端开的录像先停掉再断线
    Shutdown,
    /// 换连接目标（IR2-J-14）：本端正在录时推迟到这段录像停下再切，不截断当前这一局；
    /// 没在录（或还没连上）就立即按新目标重连
    Retarget(ObsTarget),
}

/// 命令 → 新目标；停机与命令通道关闭（发送端随 `Running` 一起 drop）给 `None`。
fn retarget_of(cmd: Option<ObsCmd>) -> Option<ObsTarget> {
    match cmd {
        Some(ObsCmd::Retarget(next)) => Some(next),
        Some(ObsCmd::Shutdown) | None => None,
    }
}

/// 一次 session 的退出原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionExit {
    /// 收到 [`ObsCmd::Shutdown`] 或命令通道关闭
    Shutdown,
    /// 与 OBS 的连接出问题，走重连
    Disconnected,
    /// 连接目标改了、且本端不在录（或刚停完）：立即按新目标重连，不走退避（IR2-J-14）
    Retarget,
}

/// 跨连接存活的录制状态（IR-D-08 / IR2-J-04）：断线只断 WebSocket，对局与 OBS 那头的录像都还在走，
/// 这些位必须活过重连。由 [`obs_task`] 持有，[`run_session`] 只在一段连接期间读写。
#[derive(Debug, Default)]
struct ObsTaskState {
    /// 本端是否拥有当前这段录像（砍剩的唯一所有权位，IR-D-08）
    owned: bool,
    /// 上一拍**已落实**的 in_game：上下沿判定的基准（IR2-J-04）。开录 / 停录失败而断线时不落实，
    /// 重连后同一条沿再判一次
    last_in_game: bool,
    /// 待生效的新连接目标（IR2-J-14）：本端在录期间改了设置，等这段录像停下再切
    pending_target: Option<ObsTarget>,
}

/// 换连接目标（IR2-J-14）。换了端点就是换了一台 OBS：上一台的录像不再认领（所有权绑端点），
/// 上下沿基准归零（新 OBS 上若正在对局中，下一拍按开局补开）；只换密码时两者都保留。
/// 旧目标的认证熔断提示随之作废（TS `configure` 先 `clearAuthError`）。
fn apply_retarget(
    target: &mut ObsTarget,
    state: &mut ObsTaskState,
    next: ObsTarget,
    status: &watch::Sender<ObsStatus>,
) {
    if next.endpoint != target.endpoint {
        if state.owned {
            // 只会发生在断线期间改地址：旧 OBS 上的录像停不了，只能交给用户
            tracing::warn!("OBS 地址已改，断线前本端在原 OBS 上开的录像未能停止，需手动停止");
        }
        state.owned = false;
        state.last_in_game = false;
    }
    *target = next;
    status.send_if_modified(|s| {
        let changed = s.auth_error.is_some();
        s.auth_error = None;
        changed
    });
}

#[derive(Debug)]
struct Running {
    cfg: ObsConfig,
    /// 任务当前（或待生效）的连接目标：只有它变了才发 [`ObsCmd::Retarget`]
    target: ObsTarget,
    cmd: mpsc::UnboundedSender<ObsCmd>,
    status: watch::Receiver<ObsStatus>,
    task: JoinHandle<()>,
}

/// OBS 自动录制集成（`obs.ts:ObsClient` + `mainIntegrations.ts:{syncObsClient,maybeObsRecord}`）。
///
/// 生命周期：[`start`](Self::start) / [`stop`](Self::stop) / [`status`](Self::status)。
/// 录像的上下沿判定在集成自己的 tokio 任务里按 [`OBS_RECONCILE_TICK`] 轮询
/// [`IntegrationHost::in_game`]，不需要外部每帧调用（TS 是 `broadcast()` 里调
/// `maybeObsRecord()`）。
#[derive(Debug, Default)]
pub struct ObsIntegration {
    running: Option<Running>,
    /// 未运行时的静态状态（拒连提示等）
    idle: ObsStatus,
}

impl ObsIntegration {
    /// 按设置启用 / 停用。
    ///
    /// - `enabled` 为假 → 停机并返回 `Ok(())`；
    /// - 配置与正在跑的一致 → 原地不动（TS `configure` 的 `changed` 判断）；
    /// - 非本机地址且未 opt-in → 停机、置 `remote_blocked` 并返回
    ///   [`IntegrationError::ObsRemoteBlocked`]；
    /// - 地址解析不出 `ws://` / `wss://` 的 host/port → 停机并返回 [`IntegrationError::ObsBadUrl`]；
    ///   `wss://` 照常起任务，只走 TLS（IR-D-14）；
    /// - 任务在跑、只是地址 / 密码变了 → 不重启任务，发 [`ObsCmd::Retarget`] 让它自己切换：
    ///   本端正在录就等这段录像停下再切（IR2-J-14，旧实现直接停任务、截断当前这一局）；
    ///   只改「允许远程」开关（地址仍放行）连命令都不发。
    ///
    /// # Errors
    ///
    /// 见上。错误只表示「这次没连上」，不影响另外两个集成。
    ///
    /// 任意线程都可调用：任务经 [`super::runtime_handle`] 投递，启动第二阶段在事件循环主线程
    /// （无 Tokio 上下文）上调用也不 panic（A2-01）。
    pub fn start(
        &mut self,
        cfg: &ObsConfig,
        host: &Arc<dyn IntegrationHost>,
    ) -> Result<(), IntegrationError> {
        if !cfg.enabled {
            self.stop();
            return Ok(());
        }
        if self
            .running
            .as_ref()
            .is_some_and(|r| &r.cfg == cfg && !r.task.is_finished())
        {
            return Ok(());
        }

        if !cfg.allow_remote && !is_loopback_obs_url(&cfg.url) {
            self.stop();
            tracing::warn!(url = %cfg.url, "OBS 非本机地址被拒连（需显式打开 obsAllowRemote）");
            self.idle = ObsStatus {
                remote_blocked: true,
                ..ObsStatus::default()
            };
            return Err(IntegrationError::ObsRemoteBlocked(cfg.url.clone()));
        }
        let Some(endpoint) = parse_obs_endpoint(&cfg.url) else {
            self.stop();
            return Err(IntegrationError::ObsBadUrl(cfg.url.clone()));
        };
        let target = ObsTarget {
            endpoint,
            password: cfg.password.clone(),
        };

        // IR2-J-14：任务还活着就交给它自己切换（在录时推迟到录像停下），不重启任务
        if let Some(r) = self.running.as_mut() {
            // 目标没变、连接也好好的（只改了「允许远程」）：连命令都不发。没连上（退避中 / 认证
            // 熔断）时照发一次同目标，立即重试并清掉熔断（TS `configure` 在 `!connected` 时同样重连）
            let quiet = r.target == target && r.status.borrow().connected;
            if !r.task.is_finished()
                && (quiet || r.cmd.send(ObsCmd::Retarget(target.clone())).is_ok())
            {
                r.target = target;
                r.cfg = cfg.clone();
                return Ok(());
            }
        }
        self.stop();

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (status_tx, status_rx) = watch::channel(ObsStatus::default());
        // 状态变化转进帧（C1-01）：连上 / 断开 / 认证熔断 / 他人录像都要让状态页看见
        super::spawn_status_forwarder(status_rx.clone(), host);
        let task = super::runtime_handle().spawn(obs_task(
            target.clone(),
            Arc::clone(host),
            status_tx,
            cmd_rx,
            ObsTimings::PRODUCTION,
        ));
        self.idle = ObsStatus::default();
        self.running = Some(Running {
            cfg: cfg.clone(),
            target,
            cmd: cmd_tx,
            status: status_rx,
            task,
        });
        Ok(())
    }

    /// 停机。
    ///
    /// 只**请求**任务收尾（本端开的录像会先 `StopRecord` 再断线），不阻塞等待。
    /// 退出流程要确保录像真的停了，用 [`stop_and_settle`](Self::stop_and_settle)。
    pub fn stop(&mut self) {
        if let Some(r) = self.running.take() {
            // 通道已关时任务本就在收尾，忽略发送失败
            let _ = r.cmd.send(ObsCmd::Shutdown);
        }
        self.idle = ObsStatus::default();
    }

    /// 停机并等任务收尾，最多等 `timeout`（TS `settleAndDisconnect`，默认
    /// [`OBS_SETTLE_QUIT_MS`]）。超时就放手，不让退出流程卡死。
    pub async fn stop_and_settle(&mut self, timeout: Duration) {
        let Some(r) = self.running.take() else {
            self.idle = ObsStatus::default();
            return;
        };
        let _ = r.cmd.send(ObsCmd::Shutdown);
        if tokio::time::timeout(timeout, r.task).await.is_err() {
            tracing::warn!("OBS 停机超时，放弃等待");
        }
        self.idle = ObsStatus::default();
    }

    /// 任务在跑（TS `ctx.obsClient` 非空）：退出时要不要为它拦一次（CR-52）。
    #[must_use]
    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// 当前状态（未运行时给静态状态，例如拒连提示）。
    #[must_use]
    pub fn status(&self) -> ObsStatus {
        self.running
            .as_ref()
            .map_or_else(|| self.idle.clone(), |r| r.status.borrow().clone())
    }
}

/// 连接 OBS。
///
/// 显式跳过 `obws` 的两处版本校验：TS 版只要 obs-websocket 是 v5 就工作，
/// 而 `obws` 0.15 要求 OBS ≥ 30.2 / 插件 ^5.5，不跳过等于把老用户挡在外面。
///
/// `timeout` 只喂给 `obws` 的 `connect_timeout`（TCP + TLS + WS 升级）；整个握手的超时由
/// [`connect_or_shutdown`] 在外面罩（IR-D-13），TLS 路径同样被罩住、同样可被停机打断。
///
/// `wss` 走 tokio-websockets 的 `Connector::new()`（`ClientConfig::builder()`，取进程默认加密实现）：
/// 进程默认由 [`crate::tls::install_process_crypto_provider`] 在 `run()` 启动时统一装好（IR2-J-07），
/// 这里不再懒装——旧实现首连 wss 才装 ring，此后重建的 reqwest 客户端随之换栈。
async fn connect_obs(
    endpoint: &ObsEndpoint,
    password: &str,
    timeout: Duration,
) -> Result<Client, obws::error::Error> {
    Client::connect_with_config(obs_connect_config(endpoint, password, timeout)).await
}

/// 端点 → `obws` 连接配置。`tls` 只由 scheme 决定（IR-D-14）：`wss` 为真、`ws` 为假，
/// 没有「TLS 失败再试明文」的第二套配置。
fn obs_connect_config<'a>(
    endpoint: &'a ObsEndpoint,
    password: &'a str,
    timeout: Duration,
) -> ConnectConfig<&'a str, &'a str> {
    ConnectConfig {
        host: endpoint.host.as_str(),
        port: endpoint.port,
        password: (!password.is_empty()).then_some(password),
        // `events` 特性未启用时 obws 自己发 EventSubscription::NONE（= OBS_EVENT_SUBSCRIPTIONS）
        event_subscriptions: None,
        tls: endpoint.tls,
        broadcast_capacity: obws::client::DEFAULT_BROADCAST_CAPACITY,
        connect_timeout: timeout,
        dangerous: Some(DangerousConnectConfig {
            skip_studio_version_check: true,
            skip_websocket_version_check: true,
        }),
    }
}

/// 错误链里的 TLS 层错误（`wss` 握手 / 证书校验失败）。
///
/// obws 顶层只说「连不上」（`Error::Connect`），真正的原因在链尾：tokio-rustls 把 rustls 错误
/// 包成 `io::Error(InvalidData)`，tokio-websockets 也可能直接给 `Error::Rustls`。两种形态都认。
fn tls_failure(err: &obws::error::Error) -> Option<&tokio_rustls::rustls::Error> {
    let mut cur: Option<&(dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cur {
        if let Some(tls) = e.downcast_ref::<tokio_rustls::rustls::Error>() {
            return Some(tls);
        }
        if let Some(tls) = e
            .downcast_ref::<std::io::Error>()
            .and_then(|io| io.get_ref())
            .and_then(|inner| inner.downcast_ref::<tokio_rustls::rustls::Error>())
        {
            return Some(tls);
        }
        cur = e.source();
    }
    None
}

/// 整条错误链拼成一行（相邻重复的去掉：`#[error(transparent)]` 会让同一句出现两次）。
fn error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut out = err.to_string();
    let mut cur = err.source();
    while let Some(e) = cur {
        let msg = e.to_string();
        if !out.ends_with(&msg) {
            out.push_str(": ");
            out.push_str(&msg);
        }
        cur = e.source();
    }
    out
}

/// 非认证类连接失败的日志：带整条错误链；`wss` 的 TLS 层失败单独点名，并写明不会回落明文。
fn log_connect_failure(err: &obws::error::Error, tls: bool) {
    let chain = error_chain(err);
    if let Some(tls_err) = tls_failure(err) {
        tracing::warn!(
            error = %chain,
            tls_error = %tls_err,
            "OBS wss:// TLS 握手失败（证书须由公共 CA 签发且与主机名匹配；不会改用明文 ws:// 重试），退避后重试"
        );
    } else {
        tracing::warn!(error = %chain, tls, "OBS 连接失败，退避后重试");
    }
}

/// 一条 OBS 请求的失败（[`obs_request`]）。
#[derive(Debug)]
enum ObsRequestError {
    /// obws 报错：请求发不出去、连接已断、或 OBS 回了失败状态
    Failed(obws::error::Error),
    /// 超时没等到应答：对端可能已经照办，只是应答丢了
    TimedOut(Duration),
}

impl std::fmt::Display for ObsRequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Failed(e) => write!(f, "{e}"),
            Self::TimedOut(t) => write!(f, "{} ms 内没有应答", t.as_millis()),
        }
    }
}

/// 给一条 OBS 请求罩上应答超时（[`OBS_REQUEST_TIMEOUT_MS`]，计划外修复）；调用方把两种失败都按
/// 断线处理（退出会话、退避重连），重连后按 `GetRecordStatus` 实况收敛。
async fn obs_request<T>(
    request: impl std::future::Future<Output = Result<T, obws::error::Error>>,
    timeout: Duration,
) -> Result<T, ObsRequestError> {
    match tokio::time::timeout(timeout, request).await {
        Ok(Ok(value)) => Ok(value),
        Ok(Err(e)) => Err(ObsRequestError::Failed(e)),
        Err(_) => Err(ObsRequestError::TimedOut(timeout)),
    }
}

/// 一次建连的结局（IR-D-13）。
#[derive(Debug)]
enum ConnectOutcome<T, E> {
    /// 握手完成
    Connected(T),
    /// 握手失败（认证熔断 / 连不上 / 版本校验等）
    Failed(E),
    /// 整个握手（含等 Identified / GetVersion）超过 `timeout`：走退避重连
    TimedOut,
    /// 连接期间收到停机（或命令通道关闭）：任务立即退出
    Shutdown,
    /// 连接期间改了连接目标（IR2-J-14）：放弃这次握手，立即按新目标重连
    Retarget(ObsTarget),
}

/// 把**整个**握手罩在 `timeout` 里，并与停机命令一起 `select!`（IR-D-13）。
///
/// `obws` 的 `connect_timeout` 只覆盖 TCP 与 WS 升级：OBS 回了 Hello 之后不再应答时，
/// 旧实现永远挂在 `connect_obs(..).await` 上——状态恒为「未连接」、不再重连，改设置时旧任务泄露；
/// 连接期间关掉集成也收不到停机。`biased;` + 命令放第一位：停机与握手同时就绪时停机优先，
/// 不会「先连上、再开录、再停」留下一段不到一秒的录像。
async fn connect_or_shutdown<T, E>(
    connect: impl std::future::Future<Output = Result<T, E>>,
    timeout: Duration,
    cmd: &mut mpsc::UnboundedReceiver<ObsCmd>,
) -> ConnectOutcome<T, E> {
    tokio::select! {
        biased;
        msg = cmd.recv() => match retarget_of(msg) {
            Some(next) => ConnectOutcome::Retarget(next),
            None => ConnectOutcome::Shutdown,
        },
        res = tokio::time::timeout(timeout, connect) => match res {
            Ok(Ok(client)) => ConnectOutcome::Connected(client),
            Ok(Err(err)) => ConnectOutcome::Failed(err),
            Err(_) => ConnectOutcome::TimedOut,
        },
    }
}

/// 连接错误 → 认证熔断原因；不是认证类返回 `None`（可重连）。
fn classify_auth_error(err: &obws::error::Error, has_password: bool) -> Option<ObsAuthError> {
    let obws::error::Error::Handshake(h) = err else {
        return None;
    };
    let obws::client::HandshakeError::ConnectionClosed(details) = h else {
        return None;
    };
    let code = details.as_ref().map(|d| u16::from(d.code));
    if !obs_close_is_fatal_auth(code) {
        return None;
    }
    // 没配密码却被 4009 踢：TS 在收到带 salt/challenge 的 Hello 时就提前熔断成
    // 'auth-required'；obws 把 Identify 发出去才被踢，成因一样，文案也一样。
    Some(if has_password {
        ObsAuthError::AuthFailed
    } else {
        ObsAuthError::AuthRequired
    })
}

/// `WebSocketCloseCode` 的口径守卫：obws 的枚举值必须与 TS 写死的三个数字一致。
fn obws_close_code_matches_ts() -> bool {
    u16::from(WebSocketCloseCode::NotIdentified) == OBS_CLOSE_NOT_IDENTIFIED
        && u16::from(WebSocketCloseCode::AlreadyIdentified) == OBS_CLOSE_ALREADY_IDENTIFIED
        && u16::from(WebSocketCloseCode::AuthenticationFailed) == OBS_CLOSE_AUTHENTICATION_FAILED
}

/// OBS 任务主体：连接 → session → 退避重连；认证熔断则停在原地等停机或新目标。
///
/// `timings` 生产恒为 [`ObsTimings::PRODUCTION`]，单测注入短值。
/// 每次重连都用当前的 `target`：`wss` 失败后仍按 TLS 重试，不回落明文（IR-D-14）。
/// 改设置不再重启任务（IR2-J-14）：[`ObsCmd::Retarget`] 在连接中 / 退避中 / 熔断中立即生效，
/// 会话中本端在录时记成待生效，等这段录像停下再切。
async fn obs_task(
    mut target: ObsTarget,
    host: Arc<dyn IntegrationHost>,
    status: watch::Sender<ObsStatus>,
    mut cmd: mpsc::UnboundedReceiver<ObsCmd>,
    timings: ObsTimings,
) {
    debug_assert!(
        obws_close_code_matches_ts(),
        "obws 的关闭码与 TS 口径不一致"
    );
    let mut backoff = timings.reconnect_min_ms;
    // IR-D-08 / IR2-J-04：所有权与上下沿基准提到任务作用域，跨重连存活——`run_session` 每次断线
    // 都会退出，局部变量会把「我们自己开的录像」与「断线前正在对局中」一起忘掉（旧实现重连后
    // `last_in_game` 从 false 起算，断线期间的终局下沿永远补不上，录像一直录下去）。换端点时由
    // `apply_retarget` 清零，不会串到别的 OBS。
    let mut state = ObsTaskState::default();
    loop {
        if let Some(next) = state.pending_target.take() {
            apply_retarget(&mut target, &mut state, next, &status);
            backoff = timings.reconnect_min_ms;
        }
        let connecting = connect_obs(&target.endpoint, &target.password, timings.handshake);
        let reconnect_now = match connect_or_shutdown(connecting, timings.handshake, &mut cmd).await
        {
            // IR-D-13：连接期间收到停机——还没连上，也就没有要收尾的录像
            ConnectOutcome::Shutdown => return,
            ConnectOutcome::Retarget(next) => {
                state.pending_target = Some(next);
                true
            }
            ConnectOutcome::TimedOut => {
                tracing::warn!("OBS 握手超时（等不到 Identified / GetVersion），退避后重试");
                false
            }
            ConnectOutcome::Connected(client) => {
                backoff = timings.reconnect_min_ms;
                match serve_connection(&client, &host, &status, &mut cmd, &mut state, timings).await
                {
                    SessionExit::Shutdown => return,
                    SessionExit::Retarget => true,
                    SessionExit::Disconnected => false,
                }
            }
            ConnectOutcome::Failed(err) => {
                if let Some(reason) = classify_auth_error(&err, !target.password.is_empty()) {
                    tracing::warn!(?reason, "OBS 认证失败，停止重连（改密码后会重连）");
                    status.send_modify(|s| {
                        s.connected = false;
                        s.foreign_recording = false;
                        s.auth_error = Some(reason);
                    });
                    // 熔断：无限重连只会 10/20/40/60 s 循环打服务端。原地等新目标（改设置）或停机
                    match retarget_of(cmd.recv().await) {
                        Some(next) => {
                            state.pending_target = Some(next);
                            continue;
                        }
                        None => return,
                    }
                }
                log_connect_failure(&err, target.endpoint.tls);
                false
            }
        };
        if reconnect_now {
            continue;
        }
        let delay = apply_reconnect_jitter(backoff, rand::random::<f64>());
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(delay)) => {}
            msg = cmd.recv() => match retarget_of(msg) {
                // 退避中改了设置：不等满这一轮，立即按新目标重连
                Some(next) => {
                    state.pending_target = Some(next);
                    continue;
                }
                None => return,
            },
        }
        // 指数退避，上限 60 s（抖动只作用于本次等待，不抬高上限）
        backoff = (backoff * 2).min(OBS_RECONNECT_MAX_MS);
    }
}

/// 一次连上之后：先按实况对账所有权（IR-D-08），再跑会话；会话结束（断线 / 停机 / 换目标）
/// 时撤掉「已连接」与他人录像提示。
///
/// 首条对账请求失败（obws 报错或应答超时）与会话中任何一条请求失败同口径：按断线处理、退避重连，
/// **不动所有权**，也不置「已连接」（NEW-integ-03）。
async fn serve_connection(
    client: &Client,
    host: &Arc<dyn IntegrationHost>,
    status: &watch::Sender<ObsStatus>,
    cmd: &mut mpsc::UnboundedReceiver<ObsCmd>,
    state: &mut ObsTaskState,
    timings: ObsTimings,
) -> SessionExit {
    // 断线期间没法观察对端：重连后先按实况对一次账，而不是简单清零——
    // 如果 OBS 那头其实还在录（掉线只是 WS 抖动），这段录像仍然是我们的。
    let active = match obs_request(client.recording().status(), timings.request).await {
        Ok(st) => st.active,
        Err(e) => {
            // NEW-integ-03：这条请求超时正是 OBS 过载（IR2-J-04 断线的原始场景）的常态。旧实现把失败当成
            // 「OBS 没在录」：所有权清零、照常进会话，下一次对账看到在录只提示「他人录像」，终局也不再停录。
            // 现在按断线处理，所有权与上下沿基准原样留给下一次连接，重连后按实况再对账。
            tracing::warn!(error = %e, "OBS 连上后查录像状态失败，按断线处理（保留本端录像的所有权）");
            return SessionExit::Disconnected;
        }
    };
    let (owned, foreign) = reconcile_after_reconnect(state.owned, active);
    state.owned = owned;
    status.send_modify(|s| {
        s.connected = true;
        s.auth_error = None;
        s.foreign_recording = foreign;
    });
    let exit = run_session(client, host, status, cmd, state, timings).await;
    // 断线后无法观察对端录像状态：不保留可能过时的他人录像提示
    // （`state` 本身留着——下次重连按上面的收敛逻辑重新对账，第一拍补错过的沿）
    status.send_modify(|s| {
        s.connected = false;
        s.foreign_recording = false;
    });
    exit
}

/// 已连接期间的主循环：按节拍判上下沿，按较慢的节拍对账录像实况。
///
/// `state`（所有权位 + 上下沿基准）由调用方（[`obs_task`]）持有并跨重连存活（IR-D-08 /
/// IR2-J-04）：本函数只在这一段连接期间读写它，断线退出时把当前值留给调用方，重连前先按
/// [`reconcile_after_reconnect`] 收敛所有权，第一拍按 [`obs_tick_action`] 补断线期间错过的沿。
async fn run_session(
    client: &Client,
    host: &Arc<dyn IntegrationHost>,
    status: &watch::Sender<ObsStatus>,
    cmd: &mut mpsc::UnboundedReceiver<ObsCmd>,
    state: &mut ObsTaskState,
    timings: ObsTimings,
) -> SessionExit {
    let mut stop_at: Option<Instant> = None;
    // IR2-J-04：本次连接的第一拍
    let mut first_tick = true;

    let mut tick = tokio::time::interval(OBS_RECONCILE_TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut poll = tokio::time::interval(timings.status_poll);
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        // IR2-J-14：改过的连接目标在本端不在录时生效——没在录就是收到当下，在录就是这段录像停下之后
        if state.pending_target.is_some() && !state.owned {
            return SessionExit::Retarget;
        }
        // `stop_at` 为空时给一个远期的 deadline，让 select 分支形状保持一致
        let stop_deadline = stop_at.unwrap_or_else(|| Instant::now() + Duration::from_secs(3600));
        tokio::select! {
            // IR-D-13：停机优先——与首拍 tick 同时就绪时不再随机挑一个先跑
            biased;
            msg = cmd.recv() => {
                if let Some(next) = retarget_of(msg) {
                    if state.owned {
                        tracing::info!("OBS 连接设置已改：本端正在录像，等这段录像停下再按新设置重连");
                    }
                    state.pending_target = Some(next);
                    continue;
                }
                if state.owned {
                    // 退出前 best-effort 停掉本端开的录像（TS settleAndDisconnect 的核心）
                    if let Err(e) = obs_request(client.recording().stop(), timings.request).await {
                        tracing::warn!(error = %e, "退出前停止 OBS 录像失败");
                    }
                }
                return SessionExit::Shutdown;
            }
            () = tokio::time::sleep_until(stop_deadline), if stop_at.is_some() => {
                stop_at = None;
                let stopped = stop_recording(client, &mut state.owned, status, timings.request).await;
                if stopped.is_err() {
                    return SessionExit::Disconnected;
                }
            }
            _ = tick.tick() => {
                // 闩的读取（含「不在对局中就解闩」）由宿主做（CR-51）
                let awaiting = host.awaiting_fresh_game_state();
                let in_game = obs_effective_in_game(
                    host.in_game(),
                    obs_process_allows_recording(
                        crate::policy::Platform::current(),
                        host.hs_process_running(),
                    ),
                    awaiting,
                );
                let action = obs_tick_action(
                    state,
                    in_game,
                    host.game_has_result(),
                    awaiting,
                    stop_at.is_some(),
                    first_tick,
                );
                first_tick = false;
                match action {
                    ObsRecordAction::Start => {
                        stop_at = None;
                        let started =
                            start_recording(client, &mut state.owned, status, timings.request).await;
                        if started.is_err() {
                            return SessionExit::Disconnected;
                        }
                    }
                    ObsRecordAction::StopDelayed => {
                        stop_at = Some(Instant::now() + Duration::from_millis(OBS_STOP_DELAY_MS));
                    }
                    ObsRecordAction::StopNow => {
                        stop_at = None;
                        let stopped =
                            stop_recording(client, &mut state.owned, status, timings.request).await;
                        if stopped.is_err() {
                            return SessionExit::Disconnected;
                        }
                    }
                    ObsRecordAction::None => {}
                }
                // 动作落实之后才记下这一拍（IR2-J-04）：开录 / 停录失败而断线时，重连后同一条沿再判一次
                state.last_in_game = in_game;
            }
            _ = poll.tick() => {
                match obs_request(client.recording().status(), timings.request).await {
                    Ok(st) => note_record_status(st.active, &mut state.owned, status),
                    Err(e) => {
                        tracing::warn!(error = %e, "OBS GetRecordStatus 失败，按断线处理");
                        return SessionExit::Disconnected;
                    }
                }
            }
        }
    }
}

/// 对账节拍的一次 `GetRecordStatus` 结果：在录但不是本端开的 → 置「他人录像」提示（不认领、
/// 不打断，P3-28）；不在录 → 所有权作废、撤提示。
fn note_record_status(active: bool, owned: &mut bool, status: &watch::Sender<ObsStatus>) {
    if active {
        let next = !*owned;
        status.send_if_modified(|s| {
            let changed = s.foreign_recording != next;
            s.foreign_recording = next;
            changed
        });
    } else {
        *owned = false;
        status.send_if_modified(|s| {
            let changed = s.foreign_recording;
            s.foreign_recording = false;
            changed
        });
    }
}

/// 开局开录：他人已在录就**不认领、不打断**，只置提示位。
async fn start_recording(
    client: &Client,
    owned: &mut bool,
    status: &watch::Sender<ObsStatus>,
    timeout: Duration,
) -> Result<(), ()> {
    let active = match obs_request(client.recording().status(), timeout).await {
        Ok(st) => st.active,
        Err(e) => {
            tracing::warn!(error = %e, "OBS 开录前查状态失败");
            return Err(());
        }
    };
    if active {
        if !*owned {
            tracing::info!("OBS 已有非本端启动的录像，本局不再另开");
            status.send_modify(|s| s.foreign_recording = true);
        }
        return Ok(());
    }
    match obs_request(client.recording().start(), timeout).await {
        Ok(()) => {
            *owned = true;
            status.send_modify(|s| s.foreign_recording = false);
            Ok(())
        }
        Err(e) => {
            if matches!(e, ObsRequestError::TimedOut(_)) {
                // 应答可能只是丢了：先按「已开」记所有权，重连后按 GetRecordStatus 实况收敛
                // （真没开就在那一步作废）——免得 OBS 其实开了录却被当成他人录像、终局不停
                *owned = true;
            }
            tracing::warn!(error = %e, "OBS StartRecord 失败");
            Err(())
        }
    }
}

/// 终局停录：**只停本端开的**（`owned`）。
async fn stop_recording(
    client: &Client,
    owned: &mut bool,
    status: &watch::Sender<ObsStatus>,
    timeout: Duration,
) -> Result<(), ()> {
    if !*owned {
        return Ok(());
    }
    match obs_request(client.recording().stop(), timeout).await {
        Ok(path) => {
            tracing::info!(path = %path, "OBS 录像已停止");
            *owned = false;
            status.send_modify(|s| s.foreign_recording = false);
            Ok(())
        }
        Err(e) => {
            tracing::warn!(error = %e, "OBS StopRecord 失败");
            Err(())
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Arc, time::Duration};

    use hm_core::types::AppSettings;

    use super::super::{test_host::StubHost, IntegrationError, IntegrationHost};
    use super::{
        apply_reconnect_jitter, classify_auth_error, connect_obs, connect_or_shutdown, error_chain,
        is_loopback_obs_url, obs_awaiting_fresh_after_probe, obs_close_is_fatal_auth,
        obs_connect_config, obs_effective_in_game, obs_escalate_on_latch,
        obs_process_allows_recording, obs_record_transition, obs_should_clear_awaiting_fresh,
        obs_task, obs_tick_action, obws_close_code_matches_ts, parse_obs_endpoint,
        reconcile_after_reconnect, settle_awaiting_fresh, tls_failure, ConnectOutcome, ObsCmd,
        ObsConfig, ObsEndpoint, ObsIntegration, ObsRecordAction, ObsStatus, ObsTarget,
        ObsTaskState, ObsTimings, OBS_AUTH_FAILED_I18N, OBS_CLOSE_ALREADY_IDENTIFIED,
        OBS_CLOSE_AUTHENTICATION_FAILED, OBS_DEFAULT_PORT, OBS_EVENT_SUBSCRIPTIONS,
        OBS_HANDSHAKE_TIMEOUT_MS, OBS_RECONNECT_MAX_MS, OBS_RECONNECT_MIN_MS,
        OBS_REQUEST_TIMEOUT_MS, OBS_SETTLE_QUIT_MS, OBS_STOP_DELAY_MS,
    };

    /// 假 OBS 只做一件事：发带 `salt` / `challenge` 的 Hello，收下客户端的第一帧（Identify）后断开，
    /// 交回其中的 `d.authentication`（没有就是 `Null`）。鉴权串由 `obws` 算，三组官方向量经它对拍：
    /// `obws` 换实现或升级导致口径漂移时这里先红。
    async fn identify_authentication<F>(
        salt: &str,
        challenge: &str,
        connect: impl FnOnce(ObsEndpoint) -> F,
    ) -> serde_json::Value
    where
        F: std::future::Future<Output = Result<obws::Client, obws::error::Error>>,
    {
        use futures_util::{SinkExt as _, StreamExt as _};
        use tokio_websockets::Message;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("监听");
        let port = listener.local_addr().expect("端口").port();
        let hello = serde_json::json!({
            "op": 0,
            "d": {
                "obsWebSocketVersion": "5.5.0",
                "rpcVersion": 1,
                "authentication": { "challenge": challenge, "salt": salt }
            }
        })
        .to_string();
        let server = async move {
            let (sock, _) = listener.accept().await.expect("客户端连上");
            let (_, mut ws) = tokio_websockets::ServerBuilder::new()
                .accept(sock)
                .await
                .expect("WS 升级");
            ws.send(Message::text(hello)).await.expect("发 Hello");
            let identify = ws.next().await.expect("收到 Identify").expect("帧完好");
            serde_json::from_str::<serde_json::Value>(identify.as_text().expect("文本帧"))
                .expect("Identify 是 JSON")
        };
        let limit = Duration::from_secs(10);
        let (identify, client) = tokio::join!(
            tokio::time::timeout(limit, server),
            tokio::time::timeout(limit, connect(ep("127.0.0.1", port, false))),
        );
        assert!(
            client.expect("客户端要在断开后返回").is_err(),
            "没有 Identified 不该连上"
        );
        let identify = identify.expect("服务端没等到 Identify");
        assert_eq!(
            identify["op"], 1,
            "Hello 之后的第一帧是 Identify：{identify}"
        );
        identify["d"]["authentication"].clone()
    }

    /// `obsAuth.test.ts:41` —— 简单向量（期望值由 node:crypto 预计算），走生产的 [`connect_obs`]。
    #[tokio::test]
    async fn auth_vector_simple() {
        let auth = identify_authentication("salt", "challenge", |e| async move {
            connect_obs(&e, "test", Duration::from_secs(5)).await
        })
        .await;
        assert_eq!(auth, "e8+6Scly80/OsQGEYK6+RY6JrukPbvA3qve+QIjpdno=");
    }

    /// `obsAuth.test.ts:52` —— obs-websocket 协议文档示例盐 / 挑战，走生产的 [`connect_obs`]。
    #[tokio::test]
    async fn auth_vector_protocol_doc() {
        let auth = identify_authentication(
            "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=",
            "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=",
            |e| async move { connect_obs(&e, "supersecretpassword", Duration::from_secs(5)).await },
        )
        .await;
        assert_eq!(auth, "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4=");
    }

    /// `obsAuth.test.ts:62` —— 空密码仍按规范哈希。生产不配密码时不交给 `obws`（Identify 不带鉴权串，
    /// 要认证的 OBS 回 4009 → 「需要密码」），所以向量本身直接把 `Some("")` 交给 `obws` 对拍。
    #[tokio::test]
    async fn auth_vector_empty_password() {
        let auth = identify_authentication("s", "c", |e| async move {
            let mut config = obs_connect_config(&e, "", Duration::from_secs(5));
            assert_eq!(config.password, None, "生产不配密码时不交给 obws");
            config.password = Some("");
            obws::Client::connect_with_config(config).await
        })
        .await;
        assert_eq!(auth, "kmEaZ9AUg7cRF07bRxvHT8JbwCU8B7877A/FP6woVNY=");

        let unset = identify_authentication("s", "c", |e| async move {
            connect_obs(&e, "", Duration::from_secs(5)).await
        })
        .await;
        assert_eq!(unset, serde_json::Value::Null, "没配密码不带鉴权串");
    }

    /// `obsAuth.test.ts:68` —— 抖动在 ±15% 范围内。
    #[test]
    fn jitter_stays_within_15_percent() {
        assert_eq!(apply_reconnect_jitter(10_000, 0.0), 8_500);
        assert_eq!(apply_reconnect_jitter(10_000, 1.0), 11_500);
        assert_eq!(apply_reconnect_jitter(10_000, 0.5), 10_000);
        // 下限 1：再小的输入也不能退化成 0 导致忙等
        assert_eq!(apply_reconnect_jitter(0, 0.5), 1);
    }

    #[test]
    fn fatal_auth_close_codes() {
        assert!(obs_close_is_fatal_auth(Some(4007)));
        assert!(obs_close_is_fatal_auth(Some(OBS_CLOSE_ALREADY_IDENTIFIED)));
        assert!(obs_close_is_fatal_auth(Some(
            OBS_CLOSE_AUTHENTICATION_FAILED
        )));
        // 普通异常断开仍可重连
        assert!(!obs_close_is_fatal_auth(Some(1006)));
        assert!(!obs_close_is_fatal_auth(Some(1000)));
        assert!(!obs_close_is_fatal_auth(None));
        assert_eq!(OBS_AUTH_FAILED_I18N, "status.obsAuthFailed");
    }

    /// obws 的关闭码枚举必须与 TS 写死的三个数字一致（口径守卫）。
    #[test]
    fn obws_close_codes_match_ts() {
        assert!(obws_close_code_matches_ts());
    }

    /// `obsAuth.test.ts` 的 `isLoopbackObsUrl` 口径。
    #[test]
    fn loopback_only_by_default() {
        assert!(is_loopback_obs_url("ws://127.0.0.1:4455"));
        assert!(is_loopback_obs_url("ws://127.0.0.2:4455"));
        assert!(is_loopback_obs_url("ws://127.255.255.255:4455"));
        assert!(is_loopback_obs_url("ws://localhost:4455"));
        assert!(is_loopback_obs_url("ws://LOCALHOST:4455"));
        assert!(is_loopback_obs_url("ws://[::1]:4455"));
        assert!(is_loopback_obs_url("wss://127.0.0.1:4455"));
        // 非回环 / 非 ws 协议 / 非法 URL
        assert!(!is_loopback_obs_url("ws://192.168.1.4:4455"));
        assert!(!is_loopback_obs_url("ws://obs.example.com:4455"));
        assert!(!is_loopback_obs_url("http://127.0.0.1:4455"));
        assert!(!is_loopback_obs_url("127.0.0.1:4455"));
        assert!(!is_loopback_obs_url(""));
        // WHATWG 的 IPv4 解析会把缺位补齐（`127.0.0` → `127.0.0.0`、`127.1` → `127.0.0.1`），
        // TS 侧 `new URL(...).hostname` 拿到的就是补齐后的形态，两边同样判为本机。
        // 已用 node 对拍：`new URL('ws://127.0.0:4455').hostname === '127.0.0.0'`。
        assert!(is_loopback_obs_url("ws://127.0.0:4455"));
        assert!(is_loopback_obs_url("ws://127.1:4455"));
        // 段越界时 URL 解析本身就失败（TS 的 `new URL` 抛异常）
        assert!(!is_loopback_obs_url("ws://127.0.0.256:4455"));
    }

    fn ep(host: &str, port: u16, tls: bool) -> ObsEndpoint {
        ObsEndpoint {
            host: host.to_owned(),
            port,
            tls,
        }
    }

    /// 不带密码的连接目标（任务级用例的起点）。
    fn target(endpoint: ObsEndpoint) -> ObsTarget {
        ObsTarget {
            endpoint,
            password: String::new(),
        }
    }

    #[test]
    fn endpoint_parsing() {
        assert_eq!(
            parse_obs_endpoint("ws://127.0.0.1:4455"),
            Some(ep("127.0.0.1", 4455, false))
        );
        // 没写端口时用 obs-websocket 的默认 4455，而不是 ws 的 80
        assert_eq!(
            parse_obs_endpoint("ws://127.0.0.1"),
            Some(ep("127.0.0.1", OBS_DEFAULT_PORT, false))
        );
        assert_eq!(
            parse_obs_endpoint("ws://[::1]:4455"),
            Some(ep("[::1]", 4455, false))
        );
        // wss（IR-D-14）：scheme 大小写不敏感；显式端口原样；没写端口按 443（TLS 反向代理惯例，
        // 与 TS `new WebSocket` 一致）。`url` 会把 `:443` 规范化掉，显式写了也必须是 443 而不是 4455
        assert_eq!(
            parse_obs_endpoint("wss://obs.example.com:4455"),
            Some(ep("obs.example.com", 4455, true))
        );
        assert_eq!(
            parse_obs_endpoint("WSS://127.0.0.1:4466"),
            Some(ep("127.0.0.1", 4466, true))
        );
        assert_eq!(
            parse_obs_endpoint("wss://obs.example.com:443"),
            Some(ep("obs.example.com", 443, true))
        );
        assert_eq!(
            parse_obs_endpoint("wss://obs.example.com"),
            Some(ep("obs.example.com", 443, true))
        );
        assert_eq!(
            parse_obs_endpoint("wss://[::1]:8443"),
            Some(ep("[::1]", 8443, true))
        );
        // 其余 scheme / 缺 host / 不是 URL 一律拒绝
        assert_eq!(parse_obs_endpoint("http://127.0.0.1:4455"), None);
        assert_eq!(parse_obs_endpoint("https://127.0.0.1:4455"), None);
        assert_eq!(parse_obs_endpoint("wss://"), None);
        assert_eq!(parse_obs_endpoint("nonsense"), None);
    }

    /// IR-D-14：`wss://` 选 TLS、`ws://` 选明文，只由 scheme 决定，不再静默降级成明文。
    /// `start()` 对 `wss` 照常起任务（本机与 opt-in 的远程一样），不再回 `ObsBadUrl`。
    #[tokio::test]
    async fn wss_selects_tls_and_ws_stays_plaintext() {
        // 生产由 run() 装进程默认加密实现（IR2-J-07）；单测进程没走 run()，要连 wss 的用例自己装
        crate::tls::install_process_crypto_provider();
        let timeout = Duration::from_secs(7);
        let wss = parse_obs_endpoint("wss://obs.example.com:4455").expect("wss 可解析");
        let cfg = obs_connect_config(&wss, "pw", timeout);
        assert!(cfg.tls, "wss 必须走 TLS");
        assert_eq!((cfg.host, cfg.port), ("obs.example.com", 4455));
        assert_eq!(cfg.password, Some("pw"));
        assert_eq!(cfg.connect_timeout, timeout);
        assert!(cfg
            .dangerous
            .as_ref()
            .is_some_and(|d| d.skip_studio_version_check && d.skip_websocket_version_check));

        let ws = parse_obs_endpoint("ws://127.0.0.1:4455").expect("ws 可解析");
        let cfg = obs_connect_config(&ws, "", timeout);
        assert!(!cfg.tls, "ws 不得尝试 TLS");
        assert_eq!((cfg.host, cfg.port), ("127.0.0.1", 4455));
        assert_eq!(cfg.password, None);

        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut obs = ObsIntegration::default();
        // 端口 1 上没有服务：任务起得来、连接失败进退避；远程用 TEST-NET-1 的 IP，免得走 DNS
        for (url, allow_remote) in [("wss://127.0.0.1:1", false), ("wss://192.0.2.1:1", true)] {
            obs.start(
                &ObsConfig {
                    enabled: true,
                    url: url.to_owned(),
                    password: "pw".to_owned(),
                    allow_remote,
                },
                &host,
            )
            .unwrap_or_else(|e| panic!("{url}：wss 应照常起任务：{e:?}"));
            assert!(obs.is_running(), "{url}");
            assert!(!obs.status().remote_blocked, "{url}");
            obs.stop();
        }
    }

    /// 假服务器：每收下一条连接，读到至少 3 个字节后把开头发到 `seen`，再按 `reply` 回一段明文
    /// 并把连接挂着；`reply` 为 `None` 时一个字节都不回（握手卡住）。
    async fn fake_server(
        reply: Option<&'static [u8]>,
    ) -> (
        u16,
        tokio::sync::mpsc::UnboundedReceiver<Vec<u8>>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("监听");
        let port = listener.local_addr().expect("端口").port();
        let (seen_tx, seen_rx) = tokio::sync::mpsc::unbounded_channel();
        let server = super::super::runtime_handle().spawn(async move {
            let mut held = Vec::new();
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut head = Vec::new();
                let mut buf = [0_u8; 1024];
                while head.len() < 3 {
                    match sock.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let _ = seen_tx.send(head);
                if let Some(bytes) = reply {
                    let _ = sock.write_all(bytes).await;
                    let _ = sock.flush().await;
                }
                held.push(sock);
            }
        });
        (port, seen_rx, server)
    }

    /// IR-D-14 失败语义：`wss://` 连到只说明文的服务器（obs-websocket 本身就是）时在 TLS 层失败——
    /// 服务器收到的首字节是 TLS 握手记录（0x16）而不是 `GET`，错误链里是 rustls 错误、不算认证熔断；
    /// 任务随后进退避，**不会**马上改用明文 `ws://` 再连一次。对照：`ws://` 直接发明文升级请求，
    /// 不尝试 TLS。（webpki 根证书不信任自签证书，真 TLS 端点连通列为真机复核项。）
    #[tokio::test]
    async fn wss_against_plaintext_server_fails_in_tls_without_plaintext_fallback() {
        use tokio::sync::{mpsc, watch};
        const REPLY: &[u8] = b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n";
        crate::tls::install_process_crypto_provider();
        let (port, mut seen, server) = fake_server(Some(REPLY)).await;
        let limit = Duration::from_secs(10);

        // 1. wss：TLS 握手失败，错误链点名 TLS
        let wss = ep("127.0.0.1", port, true);
        let res = tokio::time::timeout(limit, connect_obs(&wss, "", Duration::from_secs(5)))
            .await
            .expect("TLS 失败要立刻返回，而不是挂到超时");
        let Err(err) = res else {
            panic!("wss 连明文服务器不可能成功");
        };
        assert!(matches!(err, obws::error::Error::Connect(_)), "{err:?}");
        assert!(
            tls_failure(&err).is_some(),
            "错误链里要有 rustls 错误：{}",
            error_chain(&err)
        );
        assert!(
            error_chain(&err).len() > err.to_string().len(),
            "日志要带上链尾的真实原因：{}",
            error_chain(&err)
        );
        assert_eq!(
            classify_auth_error(&err, false),
            None,
            "TLS 失败不是认证熔断，按退避重试"
        );
        let head = tokio::time::timeout(limit, seen.recv())
            .await
            .expect("服务器收到连接")
            .expect("通道");
        assert_eq!(
            head.first(),
            Some(&0x16),
            "wss 首包必须是 TLS 握手记录：{head:?}"
        );
        assert!(!head.starts_with(b"GET"), "wss 不得发明文升级请求");

        // 2. ws：明文升级请求，不尝试 TLS；失败原因也与 TLS 无关
        let ws = ep("127.0.0.1", port, false);
        let res = tokio::time::timeout(limit, connect_obs(&ws, "", Duration::from_secs(5)))
            .await
            .expect("明文失败要立刻返回");
        let Err(err) = res else {
            panic!("假服务器回 400，升级不可能成功");
        };
        assert!(
            tls_failure(&err).is_none(),
            "ws 路径不该出现 TLS 错误：{}",
            error_chain(&err)
        );
        let head = tokio::time::timeout(limit, seen.recv())
            .await
            .expect("服务器收到连接")
            .expect("通道");
        assert!(
            head.starts_with(b"GET"),
            "ws 首包必须是明文 HTTP 升级请求：{head:?}"
        );

        // 3. 任务层：wss 失败后进退避（下限 8.5 s），不会马上换明文重连
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let (status_tx, status_rx) = watch::channel(ObsStatus::default());
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = super::super::runtime_handle().spawn(obs_task(
            target(wss.clone()),
            host,
            status_tx,
            cmd_rx,
            ObsTimings {
                handshake: Duration::from_secs(5),
                ..ObsTimings::PRODUCTION
            },
        ));
        let head = tokio::time::timeout(limit, seen.recv())
            .await
            .expect("任务发起连接")
            .expect("通道");
        assert_eq!(head.first(), Some(&0x16), "任务同样只走 TLS：{head:?}");
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert!(
            seen.try_recv().is_err(),
            "TLS 失败后不得立刻以明文（或任何形式）重连"
        );
        {
            let st = status_rx.borrow();
            assert!(!st.connected);
            assert_eq!(st.auth_error, None, "TLS 失败不是认证失败");
        }
        cmd_tx.send(ObsCmd::Shutdown).expect("发送停机");
        tokio::time::timeout(Duration::from_secs(3), task)
            .await
            .expect("退避期间收到停机要立即退出")
            .expect("任务不 panic");
        server.abort();
    }

    /// IR-D-13 × IR-D-14：TLS 路径同样被整个握手超时罩住、同样可被停机打断。假服务器收下 TCP
    /// 后一个字节都不回，TLS 卡在等 ServerHello。
    #[tokio::test]
    async fn tls_handshake_is_bounded_and_interruptible() {
        use tokio::sync::{mpsc, watch};
        crate::tls::install_process_crypto_provider();
        let (port, mut seen, server) = fake_server(None).await;
        let wss = ep("127.0.0.1", port, true);

        // 1. 外层握手超时照样生效（obws 自己的 connect_timeout 给 60 s，不靠它）
        let (_keep, mut rx) = mpsc::unbounded_channel::<ObsCmd>();
        let started = std::time::Instant::now();
        let out = connect_or_shutdown(
            connect_obs(&wss, "", Duration::from_secs(60)),
            Duration::from_millis(300),
            &mut rx,
        )
        .await;
        match out {
            ConnectOutcome::TimedOut => {}
            ConnectOutcome::Failed(e) => panic!("应按超时返回而不是失败：{}", error_chain(&e)),
            ConnectOutcome::Connected(_) => panic!("假服务器不回包，不可能连上"),
            ConnectOutcome::Shutdown => panic!("没有发停机"),
            ConnectOutcome::Retarget(_) => panic!("没有改连接目标"),
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        let head = tokio::time::timeout(Duration::from_secs(5), seen.recv())
            .await
            .expect("服务器收到连接")
            .expect("通道");
        assert_eq!(head.first(), Some(&0x16), "确实卡在 TLS 握手：{head:?}");

        // 2. obs_task：TLS 握手卡住期间停机立即退出
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let (status_tx, status_rx) = watch::channel(ObsStatus::default());
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = super::super::runtime_handle().spawn(obs_task(
            target(wss),
            host,
            status_tx,
            cmd_rx,
            ObsTimings {
                handshake: Duration::from_secs(60),
                ..ObsTimings::PRODUCTION
            },
        ));
        let head = tokio::time::timeout(Duration::from_secs(5), seen.recv())
            .await
            .expect("任务发起 TLS 握手")
            .expect("通道");
        assert_eq!(head.first(), Some(&0x16), "{head:?}");
        assert!(!task.is_finished(), "前提：任务卡在 TLS 握手阶段");
        assert!(!status_rx.borrow().connected);
        cmd_tx.send(ObsCmd::Shutdown).expect("发送停机");
        tokio::time::timeout(Duration::from_secs(3), task)
            .await
            .expect("TLS 握手期间收到停机要立即退出，不能等满握手超时")
            .expect("任务不 panic");
        server.abort();
    }

    /// IR-D-13：整个握手（不只是 TCP + WS 升级）罩在超时里；连接期间收到停机立即返回；
    /// 停机与握手同时就绪时停机优先（`biased`）。
    #[tokio::test]
    async fn whole_handshake_is_bounded_and_shutdown_interrupts_it() {
        use tokio::sync::mpsc;
        // 1. 握手永远不完成（OBS 回了 Hello 之后不再应答）：到点判超时，而不是永远挂着
        let (_keep, mut rx) = mpsc::unbounded_channel::<ObsCmd>();
        let started = std::time::Instant::now();
        let out = connect_or_shutdown(
            std::future::pending::<Result<(), ()>>(),
            Duration::from_millis(100),
            &mut rx,
        )
        .await;
        assert!(matches!(out, ConnectOutcome::TimedOut), "{out:?}");
        assert!(started.elapsed() < Duration::from_secs(5));
        // 2. 连接期间收到停机：立即返回
        let (tx, mut rx) = mpsc::unbounded_channel();
        tx.send(ObsCmd::Shutdown).expect("发送");
        let out = connect_or_shutdown(
            std::future::pending::<Result<(), ()>>(),
            Duration::from_secs(3600),
            &mut rx,
        )
        .await;
        assert!(matches!(out, ConnectOutcome::Shutdown), "{out:?}");
        // 3. 停机与握手同时就绪：停机优先
        let (tx, mut rx) = mpsc::unbounded_channel();
        tx.send(ObsCmd::Shutdown).expect("发送");
        let out = connect_or_shutdown(
            std::future::ready(Ok::<u8, ()>(7)),
            Duration::from_secs(1),
            &mut rx,
        )
        .await;
        assert!(matches!(out, ConnectOutcome::Shutdown), "{out:?}");
        // 4. 命令通道已关闭（发送端随 `Running` 一起 drop）同样视为停机
        let (tx, mut rx) = mpsc::unbounded_channel::<ObsCmd>();
        drop(tx);
        let out = connect_or_shutdown(
            std::future::pending::<Result<(), ()>>(),
            Duration::from_secs(3600),
            &mut rx,
        )
        .await;
        assert!(matches!(out, ConnectOutcome::Shutdown), "{out:?}");
        // 5. 正常完成 / 失败原样带回
        let (_keep, mut rx) = mpsc::unbounded_channel::<ObsCmd>();
        let out = connect_or_shutdown(
            std::future::ready(Ok::<u8, ()>(7)),
            Duration::from_secs(1),
            &mut rx,
        )
        .await;
        assert!(matches!(out, ConnectOutcome::Connected(7)), "{out:?}");
        let out = connect_or_shutdown(
            std::future::ready(Err::<u8, &str>("refused")),
            Duration::from_secs(1),
            &mut rx,
        )
        .await;
        assert!(matches!(out, ConnectOutcome::Failed("refused")), "{out:?}");
    }

    /// IR-D-13 端到端：假 OBS 收下 TCP 连接后一个字节都不回（握手卡住）。连接期间发停机，
    /// 任务要立即退出——旧实现 `connect_obs(..).await` 不与命令一起 select，要等满握手超时。
    #[tokio::test]
    async fn obs_task_exits_on_shutdown_while_handshake_is_stuck() {
        use tokio::sync::{mpsc, watch};
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("监听");
        let port = listener.local_addr().expect("端口").port();
        let fake_obs = super::super::runtime_handle().spawn(async move {
            let mut held = Vec::new();
            while let Ok((sock, _)) = listener.accept().await {
                held.push(sock);
            }
        });
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let (status_tx, status_rx) = watch::channel(ObsStatus::default());
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = super::super::runtime_handle().spawn(obs_task(
            target(ep("127.0.0.1", port, false)),
            host,
            status_tx,
            cmd_rx,
            ObsTimings {
                handshake: Duration::from_secs(60),
                ..ObsTimings::PRODUCTION
            },
        ));
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!task.is_finished(), "前提：任务卡在握手阶段");
        assert!(!status_rx.borrow().connected);
        cmd_tx.send(ObsCmd::Shutdown).expect("发送停机");
        tokio::time::timeout(Duration::from_secs(3), task)
            .await
            .expect("连接期间收到停机要立即退出，不能等满握手超时")
            .expect("任务不 panic");
        fake_obs.abort();
    }

    /* ─────────── 假 obs-websocket v5 服务端（IR2-J-04 / IR2-J-14） ─────────── */

    /// 假服务端在每条连接握手完成时发的事件名（与 requestType 并列进 [`FakeObs::events`]）。
    const FAKE_CONNECTED: &str = "<connected>";

    /// 假 obs-websocket v5 服务端：完成 Hello / Identify / Identified，应答 `GetVersion` 与录像三条请求。
    /// OBS 那头的录像状态跨连接保存在 `recording` 里——WebSocket 断线不影响录像本身，与真 OBS 一致。
    struct FakeObs {
        port: u16,
        /// `(连接序号, requestType)`；握手完成时另发 `(序号, FAKE_CONNECTED)`。序号从 1 起
        events: tokio::sync::mpsc::UnboundedReceiver<(usize, String)>,
        /// 发一次就断开当前连接：`true` 先发关闭帧再丢掉连接（OBS 重启 WebSocket 服务同形），
        /// `false` 直接丢掉 TCP、不发关闭帧（OBS 崩溃 / 被杀同形）
        kick: tokio::sync::mpsc::UnboundedSender<bool>,
        /// `gated` 时第 2 条起每条连接要先拿到一张放行票才受理（测试借此卡住重连的时机）
        admit: tokio::sync::mpsc::UnboundedSender<()>,
        /// OBS 是否在录
        recording: Arc<std::sync::atomic::AtomicBool>,
        /// 接下来这么多条 `GetRecordStatus` 照收（照发事件）但不应答：OBS 过载同形（NEW-integ-03）
        swallow: Arc<std::sync::atomic::AtomicUsize>,
        server: tokio::task::JoinHandle<()>,
    }

    /// 假 OBS 对一条客户端消息的应答：`(requestType, 应答 JSON 文本)`；不是请求（op ≠ 6）时 `None`。
    /// JSON 形状取自 obws 0.15 自带的 mock（`tests/integration/{common,recording}.rs`）。
    fn fake_obs_reply(
        text: Option<&str>,
        recording: &std::sync::atomic::AtomicBool,
    ) -> Option<(String, String)> {
        use serde_json::{json, Value};
        use std::sync::atomic::Ordering;
        let v: Value = serde_json::from_str(text?).ok()?;
        if v["op"] != 6 {
            return None;
        }
        let request_type = v["d"]["requestType"]
            .as_str()
            .unwrap_or_default()
            .to_owned();
        let data = match request_type.as_str() {
            "GetVersion" => json!({
                "obsStudioVersion": "31.0.0",
                "obsWebSocketVersion": "5.5.0",
                "rpcVersion": 1,
                "availableRequests": [],
                "supportedImageFormats": [],
                "platform": "fake",
                "platformDescription": ""
            }),
            "GetRecordStatus" => json!({
                "outputActive": recording.load(Ordering::SeqCst),
                "outputPaused": false,
                "outputTimecode": "00:00:00.000",
                "outputDuration": 0,
                "outputBytes": 0
            }),
            "StartRecord" => {
                recording.store(true, Ordering::SeqCst);
                Value::Null
            }
            "StopRecord" => {
                recording.store(false, Ordering::SeqCst);
                json!({ "outputPath": "/tmp/hearthmate-fake-obs.mkv" })
            }
            _ => Value::Null,
        };
        let reply = json!({
            "op": 7,
            "d": {
                "requestType": request_type,
                "requestId": v["d"]["requestId"],
                "requestStatus": { "result": true, "code": 100 },
                "responseData": data
            }
        });
        Some((request_type, reply.to_string()))
    }

    /// 起一个假 OBS（见 [`FakeObs`]）。不配认证：Hello 不带 `authentication`，本端的密码不参与握手。
    async fn fake_obs(gated: bool) -> FakeObs {
        use futures_util::{SinkExt as _, StreamExt as _};
        use tokio_websockets::Message;
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
            .await
            .expect("监听");
        let port = listener.local_addr().expect("端口").port();
        let (events_tx, events) = tokio::sync::mpsc::unbounded_channel();
        let (kick, mut kick_rx) = tokio::sync::mpsc::unbounded_channel::<bool>();
        let (admit, mut admit_rx) = tokio::sync::mpsc::unbounded_channel::<()>();
        let recording = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let rec = Arc::clone(&recording);
        let swallow = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let mute = Arc::clone(&swallow);
        let server = super::super::runtime_handle().spawn(async move {
            let mut conn = 0_usize;
            loop {
                if gated && conn > 0 && admit_rx.recv().await.is_none() {
                    return;
                }
                let Ok((sock, _)) = listener.accept().await else {
                    return;
                };
                conn += 1;
                let Ok((_, mut ws)) = tokio_websockets::ServerBuilder::new().accept(sock).await
                else {
                    continue;
                };
                let hello = r#"{"op":0,"d":{"obsWebSocketVersion":"5.5.0","rpcVersion":1}}"#;
                if ws.send(Message::text(hello)).await.is_err() {
                    continue;
                }
                // Identify：内容不校验
                if !matches!(ws.next().await, Some(Ok(_))) {
                    continue;
                }
                let identified = r#"{"op":2,"d":{"negotiatedRpcVersion":1}}"#;
                if ws.send(Message::text(identified)).await.is_err() {
                    continue;
                }
                let _ = events_tx.send((conn, FAKE_CONNECTED.to_owned()));
                loop {
                    tokio::select! {
                        Some(graceful) = kick_rx.recv() => {
                            if graceful {
                                let _ = ws.send(Message::close(None, "")).await;
                            }
                            break;
                        }
                        msg = ws.next() => {
                            let Some(Ok(msg)) = msg else {
                                break;
                            };
                            let Some((request_type, reply)) = fake_obs_reply(msg.as_text(), &rec)
                            else {
                                continue;
                            };
                            let unanswered = request_type == "GetRecordStatus"
                                && mute
                                    .fetch_update(
                                        std::sync::atomic::Ordering::SeqCst,
                                        std::sync::atomic::Ordering::SeqCst,
                                        |n| n.checked_sub(1),
                                    )
                                    .is_ok();
                            let _ = events_tx.send((conn, request_type));
                            if unanswered {
                                continue;
                            }
                            if ws.send(Message::text(reply)).await.is_err() {
                                break;
                            }
                        }
                    }
                }
            }
        });
        FakeObs {
            port,
            events,
            kick,
            admit,
            recording,
            swallow,
            server,
        }
    }

    /// 在 `within` 内等第一条满足 `want(连接序号, 事件名)` 的事件，跳过其余；等不到返回 `None`。
    async fn next_matching(
        events: &mut tokio::sync::mpsc::UnboundedReceiver<(usize, String)>,
        within: Duration,
        want: impl Fn(usize, &str) -> bool,
    ) -> Option<(usize, String)> {
        let deadline = tokio::time::Instant::now() + within;
        loop {
            match tokio::time::timeout_at(deadline, events.recv()).await {
                Ok(Some((conn, name))) if want(conn, name.as_str()) => return Some((conn, name)),
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return None,
            }
        }
    }

    /// IR2-J-04：对局中本端开了录像 → WebSocket 断线 → 断线期间对局结束 → 重连：本端开的这段录像
    /// 要在重连后立即停掉。旧实现每次会话把 `last_in_game` 从 false 起算，`(false, false)` 没有下沿，
    /// 4 s 对账看到「在录且是我们的」也不动作——录像一直录到下一局终局或退出应用。
    #[tokio::test]
    async fn obs_task_stops_owned_recording_when_game_ended_while_disconnected() {
        use std::sync::atomic::Ordering;
        use tokio::sync::{mpsc, watch};
        let mut obs = fake_obs(true).await;
        let stub = Arc::new(StubHost::default());
        stub.in_game.store(true, Ordering::SeqCst);
        let host: Arc<dyn IntegrationHost> = stub.clone();
        let (status_tx, status_rx) = watch::channel(ObsStatus::default());
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = super::super::runtime_handle().spawn(obs_task(
            target(ep("127.0.0.1", obs.port, false)),
            host,
            status_tx,
            cmd_rx,
            ObsTimings {
                handshake: Duration::from_secs(5),
                reconnect_min_ms: 50,
                status_poll: Duration::from_millis(200),
                ..ObsTimings::PRODUCTION
            },
        ));
        let limit = Duration::from_secs(5);

        // 会话 1：对局中开录
        let started = next_matching(&mut obs.events, limit, |c, name| {
            c == 1 && name == "StartRecord"
        })
        .await;
        assert!(started.is_some(), "会话 1：对局中应开录");
        assert!(obs.recording.load(Ordering::SeqCst));

        // 断线：等本端察觉（放行票没给之前第二条连接受理不了，断开态是稳定的）
        obs.kick.send(true).expect("断线");
        let deadline = tokio::time::Instant::now() + limit;
        while status_rx.borrow().connected {
            assert!(
                tokio::time::Instant::now() < deadline,
                "本端应在对账节拍内察觉断线"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        // 断线期间对局结束，然后放行重连
        stub.in_game.store(false, Ordering::SeqCst);
        obs.admit.send(()).expect("放行重连");
        let reconnected = next_matching(&mut obs.events, limit, |c, name| {
            c == 2 && name == FAKE_CONNECTED
        })
        .await;
        assert!(reconnected.is_some(), "应重连上");
        let stop = next_matching(&mut obs.events, Duration::from_secs(3), |_, name| {
            name == "StopRecord"
        })
        .await;
        assert_eq!(
            stop.map(|(c, _)| c),
            Some(2),
            "重连后要补上终局下沿，停掉本端开的录像"
        );
        assert!(!obs.recording.load(Ordering::SeqCst));

        cmd_tx.send(ObsCmd::Shutdown).expect("停机");
        tokio::time::timeout(limit, task)
            .await
            .expect("停机后应退出")
            .expect("任务不 panic");
        obs.server.abort();
    }

    /// 计划外（请求应答超时）：OBS 崩溃时对端只关 TCP、不发关闭帧，obws 此后发出的第一条请求
    /// 永远等不到应答。旧实现没有请求超时，会话卡死在对账请求上、状态恒为「已连接」、不再重连；
    /// 现在按 [`ObsTimings::request`] 超时后按断线处理，退避后重连。
    #[tokio::test]
    async fn silent_tcp_drop_times_out_the_pending_request_and_reconnects() {
        use tokio::sync::{mpsc, watch};
        let mut obs = fake_obs(false).await;
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let (status_tx, status_rx) = watch::channel(ObsStatus::default());
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = super::super::runtime_handle().spawn(obs_task(
            target(ep("127.0.0.1", obs.port, false)),
            host,
            status_tx,
            cmd_rx,
            ObsTimings {
                handshake: Duration::from_secs(5),
                reconnect_min_ms: 50,
                status_poll: Duration::from_millis(200),
                request: Duration::from_millis(500),
            },
        ));
        let limit = Duration::from_secs(5);
        let first = next_matching(&mut obs.events, limit, |c, name| {
            c == 1 && name == FAKE_CONNECTED
        })
        .await;
        assert!(first.is_some(), "应连上");
        let polled = next_matching(&mut obs.events, limit, |c, name| {
            c == 1 && name == "GetRecordStatus"
        })
        .await;
        assert!(polled.is_some(), "前提：会话在对账");
        // 测试时序：假服务端在 `events_tx.send` 记下这条请求之后才把应答写回 WebSocket
        // （见 `fake_obs` 循环），`serve_connection` 要等应答 `.await` 完才把 `status.connected`
        // 置真——`next_matching` 只证明请求已发出，不保证这一轮应答已经跑完。原写法紧接着单次
        // `borrow()` 在多线程运行时上偶发落在这个往返之间，与实现无关；改成按截止时间轮询到变化
        // 为止（不加长睡眠，只是把「等一次」换成「等到位或超时」）。
        let deadline = tokio::time::Instant::now() + limit;
        while !status_rx.borrow().connected {
            assert!(
                tokio::time::Instant::now() < deadline,
                "前提：首次对账后应很快变为已连接"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        obs.kick.send(false).expect("不发关闭帧直接断 TCP");
        let again = next_matching(&mut obs.events, limit, |c, name| {
            c == 2 && name == FAKE_CONNECTED
        })
        .await;
        assert!(
            again.is_some(),
            "卡住的请求要按超时处理并重连，不能永远挂在等应答上"
        );

        cmd_tx.send(ObsCmd::Shutdown).expect("停机");
        tokio::time::timeout(limit, task)
            .await
            .expect("停机后应退出")
            .expect("任务不 panic");
        obs.server.abort();
    }

    /// NEW-integ-03：重连后第一条 `GetRecordStatus` 超时（OBS 过载——正是 IR2-J-04 断线的原始场景）要按
    /// 断线处理、保留本端录像的所有权，退避后重连再对账。旧实现把超时当成「OBS 没在录」：所有权清零、
    /// 照常进会话（不再重连），之后的对账只把这段录像当「他人录像」提示，终局也不发 `StopRecord`。
    #[tokio::test]
    async fn first_reconcile_timeout_after_reconnect_keeps_ownership() {
        use std::sync::atomic::Ordering;
        use tokio::sync::{mpsc, watch};
        let mut obs = fake_obs(true).await;
        let stub = Arc::new(StubHost::default());
        stub.in_game.store(true, Ordering::SeqCst);
        let host: Arc<dyn IntegrationHost> = stub.clone();
        let (status_tx, status_rx) = watch::channel(ObsStatus::default());
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = super::super::runtime_handle().spawn(obs_task(
            target(ep("127.0.0.1", obs.port, false)),
            host,
            status_tx,
            cmd_rx,
            ObsTimings {
                handshake: Duration::from_secs(5),
                reconnect_min_ms: 50,
                status_poll: Duration::from_millis(200),
                request: Duration::from_millis(500),
            },
        ));
        let limit = Duration::from_secs(5);

        // 会话 1：对局中开录（本端拥有）
        let started = next_matching(&mut obs.events, limit, |c, name| {
            c == 1 && name == "StartRecord"
        })
        .await;
        assert!(started.is_some(), "会话 1：对局中应开录");

        // 断线：等本端察觉（放行票没给之前第二条连接受理不了，断开态是稳定的）
        obs.kick.send(true).expect("断线");
        let deadline = tokio::time::Instant::now() + limit;
        while status_rx.borrow().connected {
            assert!(
                tokio::time::Instant::now() < deadline,
                "本端应在对账节拍内察觉断线"
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }

        // OBS 过载：第 2 条连接的首条 GetRecordStatus 照收不应答；放行第 2、3 条连接
        obs.swallow.store(1, Ordering::SeqCst);
        obs.admit.send(()).expect("放行第 2 条连接");
        obs.admit.send(()).expect("放行第 3 条连接");
        let unanswered = next_matching(&mut obs.events, limit, |c, name| {
            c == 2 && name == "GetRecordStatus"
        })
        .await;
        assert!(unanswered.is_some(), "前提：第 2 条连接发了首条对账请求");
        let reconnected = next_matching(&mut obs.events, limit, |c, name| {
            c == 3 && name == FAKE_CONNECTED
        })
        .await;
        assert!(
            reconnected.is_some(),
            "首条对账超时要按断线处理、退避后重连，不能照常进会话"
        );
        let deadline = tokio::time::Instant::now() + limit;
        while !status_rx.borrow().connected {
            assert!(
                tokio::time::Instant::now() < deadline,
                "第 3 条连接首次对账后应变为已连接"
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            !status_rx.borrow().foreign_recording,
            "本端开的录像不能被当成他人录像"
        );

        // 终局：停掉本端开的这段录像
        stub.in_game.store(false, Ordering::SeqCst);
        let stop = next_matching(&mut obs.events, limit, |_, name| name == "StopRecord").await;
        assert_eq!(stop.map(|(c, _)| c), Some(3), "所有权还在：终局照常停录");
        assert!(!obs.recording.load(Ordering::SeqCst));

        cmd_tx.send(ObsCmd::Shutdown).expect("停机");
        tokio::time::timeout(limit, task)
            .await
            .expect("停机后应退出")
            .expect("任务不 panic");
        obs.server.abort();
    }

    /// IR2-J-14：对局中改 OBS 设置（这里只改密码）不得停掉本端正在录的这一局，也不得立刻换连接；
    /// 终局在旧连接上照常停录之后再按新设置重连（口径 ①：本端在录时推迟重建）。旧实现 `start()`
    /// 发现配置不同就停旧任务（旧任务收尾时 StopRecord）、起新任务：一局被截成两段或后半局没录像。
    #[tokio::test]
    async fn changing_obs_settings_mid_game_defers_until_owned_recording_stops() {
        use std::sync::atomic::Ordering;
        let mut obs = fake_obs(false).await;
        let stub = Arc::new(StubHost::default());
        stub.in_game.store(true, Ordering::SeqCst);
        let host: Arc<dyn IntegrationHost> = stub.clone();
        let mut integration = ObsIntegration::default();
        let cfg = ObsConfig {
            enabled: true,
            url: format!("ws://127.0.0.1:{}", obs.port),
            password: "old".to_owned(),
            allow_remote: false,
        };
        integration.start(&cfg, &host).expect("起任务");
        let limit = Duration::from_secs(5);
        let started = next_matching(&mut obs.events, limit, |c, name| {
            c == 1 && name == "StartRecord"
        })
        .await;
        assert!(started.is_some(), "对局中应开录");

        // 对局中改密码
        integration
            .start(
                &ObsConfig {
                    password: "new".to_owned(),
                    ..cfg.clone()
                },
                &host,
            )
            .expect("改设置不报错");
        let early = next_matching(&mut obs.events, Duration::from_millis(1500), |_, name| {
            name == "StopRecord" || name == FAKE_CONNECTED
        })
        .await;
        assert!(
            early.is_none(),
            "对局中改设置不得停录、不得立刻换连接：{early:?}"
        );
        assert!(obs.recording.load(Ordering::SeqCst), "这一局还在录");
        assert!(integration.status().connected, "旧连接照常工作");

        // 终局：先在旧连接上停录，再按新设置重连
        stub.in_game.store(false, Ordering::SeqCst);
        let stop = next_matching(&mut obs.events, limit, |_, name| name == "StopRecord").await;
        assert_eq!(stop.map(|(c, _)| c), Some(1), "终局照常停录（旧连接上）");
        let reconnected = next_matching(&mut obs.events, limit, |c, name| {
            c == 2 && name == FAKE_CONNECTED
        })
        .await;
        assert!(reconnected.is_some(), "停录之后按新设置重连");

        integration.stop();
        obs.server.abort();
    }

    /// IR2-J-14 另一半：本端没在录时改设置（这里只改密码）立即按新设置重连，不发任何录像请求。
    #[tokio::test]
    async fn changing_obs_settings_while_idle_reconnects_immediately() {
        let mut obs = fake_obs(false).await;
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut integration = ObsIntegration::default();
        let cfg = ObsConfig {
            enabled: true,
            url: format!("ws://127.0.0.1:{}", obs.port),
            password: String::new(),
            allow_remote: false,
        };
        integration.start(&cfg, &host).expect("起任务");
        let limit = Duration::from_secs(5);
        let first = next_matching(&mut obs.events, limit, |c, name| {
            c == 1 && name == FAKE_CONNECTED
        })
        .await;
        assert!(first.is_some(), "应连上");

        integration
            .start(
                &ObsConfig {
                    password: "new".to_owned(),
                    ..cfg.clone()
                },
                &host,
            )
            .expect("改设置不报错");
        let next = next_matching(&mut obs.events, Duration::from_secs(2), |c, name| {
            name == "StartRecord" || name == "StopRecord" || (c == 2 && name == FAKE_CONNECTED)
        })
        .await;
        assert_eq!(
            next,
            Some((2, FAKE_CONNECTED.to_owned())),
            "没在录：立即按新设置重连，且不碰录像"
        );
        assert!(!obs.recording.load(std::sync::atomic::Ordering::SeqCst));

        integration.stop();
        obs.server.abort();
    }

    /// IR2-J-14：连不上而在退避中（生产退避下限 10 s）时改了地址，不等满这一轮，立即连新地址。
    #[tokio::test]
    async fn changing_obs_address_during_backoff_connects_immediately() {
        let mut obs = fake_obs(false).await;
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut integration = ObsIntegration::default();
        // 端口 1 上没有服务：连接立刻失败，任务进入 8.5–11.5 s 的退避
        let dead = ObsConfig {
            enabled: true,
            url: "ws://127.0.0.1:1".to_owned(),
            password: String::new(),
            allow_remote: false,
        };
        integration.start(&dead, &host).expect("起任务");
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(!integration.status().connected);

        integration
            .start(
                &ObsConfig {
                    url: format!("ws://127.0.0.1:{}", obs.port),
                    ..dead.clone()
                },
                &host,
            )
            .expect("改地址不报错");
        let connected = next_matching(&mut obs.events, Duration::from_secs(3), |c, name| {
            c == 1 && name == FAKE_CONNECTED
        })
        .await;
        assert!(connected.is_some(), "退避中改地址应立即连新地址");

        integration.stop();
        obs.server.abort();
    }

    #[test]
    fn process_gate_is_windows_only() {
        use crate::policy::Platform;
        assert!(!obs_process_allows_recording(Platform::Windows, false));
        assert!(obs_process_allows_recording(Platform::Windows, true));
        // 非 Windows 不拦
        assert!(obs_process_allows_recording(Platform::Other, false));
    }

    #[test]
    fn effective_in_game_needs_all_three() {
        assert!(obs_effective_in_game(true, true, false));
        assert!(!obs_effective_in_game(false, true, false));
        assert!(!obs_effective_in_game(true, false, false));
        assert!(!obs_effective_in_game(true, true, true));
        assert!(obs_should_clear_awaiting_fresh(true, false));
        // CR-51：置闩 / 解闩 / 升级停录
        assert!(
            obs_awaiting_fresh_after_probe(false, true, false),
            "刚退出置闩"
        );
        assert!(!obs_awaiting_fresh_after_probe(false, false, false));
        assert!(!obs_awaiting_fresh_after_probe(false, true, true));
        assert!(
            obs_awaiting_fresh_after_probe(true, false, true),
            "重开不解闩"
        );
        let mut latch = true;
        assert!(settle_awaiting_fresh(&mut latch, true), "残留对局中：保持");
        assert!(
            !settle_awaiting_fresh(&mut latch, false),
            "不在对局中：解闩"
        );
        assert!(!latch);
        assert_eq!(
            obs_escalate_on_latch(ObsRecordAction::StopDelayed, true, false),
            ObsRecordAction::StopNow
        );
        assert_eq!(
            obs_escalate_on_latch(ObsRecordAction::None, true, true),
            ObsRecordAction::StopNow,
            "已排的延迟停录立刻执行"
        );
        assert_eq!(
            obs_escalate_on_latch(ObsRecordAction::None, true, false),
            ObsRecordAction::None
        );
        assert_eq!(
            obs_escalate_on_latch(ObsRecordAction::StopDelayed, false, true),
            ObsRecordAction::StopDelayed
        );
        assert!(!obs_should_clear_awaiting_fresh(true, true));
        assert!(!obs_should_clear_awaiting_fresh(false, false));
    }

    /// `obs.ts:135` 的三条语义：开局开录、终局停录（有结果延后）、其余不动。
    #[test]
    fn record_transition_edges() {
        assert_eq!(
            obs_record_transition(false, true, false),
            ObsRecordAction::Start
        );
        assert_eq!(
            obs_record_transition(true, false, false),
            ObsRecordAction::StopNow
        );
        assert_eq!(
            obs_record_transition(true, false, true),
            ObsRecordAction::StopDelayed
        );
        assert_eq!(
            obs_record_transition(true, true, true),
            ObsRecordAction::None
        );
        assert_eq!(
            obs_record_transition(false, false, true),
            ObsRecordAction::None
        );
    }

    /// IR2-J-04：上下沿以跨重连存活的 `last_in_game` 为基准；本次连接的第一拍另补
    /// 「本端在录、此刻却不在对局中」的立即停（丢掉的延迟停录 / 发失败的 StopRecord）。
    #[test]
    fn tick_action_catches_up_edges_missed_while_disconnected() {
        let st = |owned, last_in_game| ObsTaskState {
            owned,
            last_in_game,
            pending_target: None,
        };
        // 断线前在对局中、重连时已终局：照样有下沿（有结果时延后 3 s）
        assert_eq!(
            obs_tick_action(&st(true, true), false, false, false, false, true),
            ObsRecordAction::StopNow
        );
        assert_eq!(
            obs_tick_action(&st(true, true), false, true, false, false, true),
            ObsRecordAction::StopDelayed
        );
        // 延迟停录随上一段连接丢了（下沿已落实）：第一拍补立即停
        assert_eq!(
            obs_tick_action(&st(true, false), false, false, false, false, true),
            ObsRecordAction::StopNow
        );
        // 不是第一拍不补：延迟停录还排着，交给 stop_at
        assert_eq!(
            obs_tick_action(&st(true, false), false, false, false, true, false),
            ObsRecordAction::None
        );
        // 不拥有录像：不停别人的
        assert_eq!(
            obs_tick_action(&st(false, false), false, false, false, false, true),
            ObsRecordAction::None
        );
        // 仍在对局中（WebSocket 只是抖了一下）：不动
        assert_eq!(
            obs_tick_action(&st(true, true), true, false, false, false, true),
            ObsRecordAction::None
        );
        // 断线期间开局：重连后补开录
        assert_eq!(
            obs_tick_action(&st(false, false), true, false, false, false, true),
            ObsRecordAction::Start
        );
        // 闩生效：延迟停录照旧升级为立即停
        assert_eq!(
            obs_tick_action(&st(true, true), false, true, true, false, false),
            ObsRecordAction::StopNow
        );
    }

    /// IR-D-08：断线重连要按实况收敛所有权，而不是一律清零——否则我们自己开的录像
    /// 在重连后第一拍会被误判成「他人录像」，终局也不会再发 `StopRecord`。
    #[test]
    fn reconnect_keeps_ownership_when_still_recording() {
        // 断线前是我们开的、重连后 OBS 还在录：仍然是我们的，不提示「他人录像」
        assert_eq!(reconcile_after_reconnect(true, true), (true, false));
    }

    #[test]
    fn reconnect_drops_ownership_when_recording_already_stopped() {
        // 断线前是我们开的，重连时录像已经停了（对端 / 用户手动停掉）：所有权作废
        assert_eq!(reconcile_after_reconnect(true, false), (false, false));
    }

    #[test]
    fn reconnect_flags_foreign_recording_when_never_owned() {
        // 断线前不是我们的，重连后发现在录：维持原判，提示他人录像、不认领
        assert_eq!(reconcile_after_reconnect(false, true), (false, true));
    }

    #[test]
    fn reconnect_stays_idle_when_nothing_recording() {
        assert_eq!(reconcile_after_reconnect(false, false), (false, false));
    }

    #[test]
    fn config_from_settings_matches_ts() {
        let mut s = AppSettings::default();
        assert_eq!(
            ObsConfig::from_settings(&s),
            ObsConfig {
                enabled: false,
                url: "ws://127.0.0.1:4455".to_owned(),
                password: String::new(),
                allow_remote: false,
            }
        );
        s.obs_enabled = true;
        s.obs_url = "  ws://127.0.0.1:4466  ".to_owned();
        s.obs_password = "pw".to_owned();
        s.obs_allow_remote = true;
        let cfg = ObsConfig::from_settings(&s);
        assert_eq!(cfg.url, "ws://127.0.0.1:4466");
        assert!(cfg.enabled && cfg.allow_remote);
        assert_eq!(cfg.password, "pw");
        // 空 URL 回落出厂默认（TS configure 的 `opts.url || 'ws://127.0.0.1:4455'`）
        s.obs_url = "   ".to_owned();
        assert_eq!(ObsConfig::from_settings(&s).url, "ws://127.0.0.1:4455");
    }

    /// 非本机地址且未 opt-in → 拒连 + `remoteBlocked`（A-18）。
    #[tokio::test]
    async fn remote_url_is_blocked_without_opt_in() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut obs = ObsIntegration::default();
        let cfg = ObsConfig {
            enabled: true,
            url: "ws://192.168.1.4:4455".to_owned(),
            password: "pw".to_owned(),
            allow_remote: false,
        };
        let err = obs.start(&cfg, &host).expect_err("非本机必须拒连");
        assert!(matches!(err, IntegrationError::ObsRemoteBlocked(u) if u == cfg.url));
        let st = obs.status();
        assert!(st.remote_blocked, "状态页要能提示为什么没连上");
        assert!(!st.connected);
        // 显式 opt-in 之后不再拒（连不连得上是另一回事，这里只看没被本地策略挡住）
        let opted = ObsConfig {
            allow_remote: true,
            ..cfg
        };
        obs.start(&opted, &host).expect("opt-in 后放行");
        assert!(!obs.status().remote_blocked);
        obs.stop();
    }

    /// 关掉开关 → 不连；地址不合法 → `ObsBadUrl`。
    #[tokio::test]
    async fn disabled_and_bad_url() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut obs = ObsIntegration::default();
        obs.start(
            &ObsConfig {
                enabled: false,
                url: "ws://127.0.0.1:4455".to_owned(),
                ..ObsConfig::default()
            },
            &host,
        )
        .expect("关掉开关不算错");
        assert_eq!(obs.status(), ObsStatus::default());

        let err = obs
            .start(
                &ObsConfig {
                    enabled: true,
                    url: "127.0.0.1:4455".to_owned(),
                    allow_remote: true,
                    ..ObsConfig::default()
                },
                &host,
            )
            .expect_err("缺协议头");
        assert!(matches!(err, IntegrationError::ObsBadUrl(_)));
    }

    /// 本机没有 OBS 时：任务起得来、状态保持未连接、`stop_and_settle` 能收尾不卡死。
    #[tokio::test]
    async fn survives_absent_obs_and_stops_cleanly() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
        let mut obs = ObsIntegration::default();
        // 端口 1 上不会有 obs-websocket，连接会立刻失败并进入退避
        obs.start(
            &ObsConfig {
                enabled: true,
                url: "ws://127.0.0.1:1".to_owned(),
                password: String::new(),
                allow_remote: false,
            },
            &host,
        )
        .expect("起任务");
        tokio::time::sleep(Duration::from_millis(50)).await;
        let st = obs.status();
        assert!(!st.connected);
        assert!(!st.remote_blocked);
        assert_eq!(st.auth_error, None, "连不上不等于认证失败");
        // 重复 stop 不抛
        obs.stop_and_settle(Duration::from_millis(500)).await;
        obs.stop();
        assert_eq!(obs.status(), ObsStatus::default());
    }

    /// 常量口径守卫（TS 同名常量）。
    #[test]
    fn constants_match_ts() {
        assert_eq!(OBS_RECONNECT_MIN_MS, 10_000);
        assert_eq!(OBS_RECONNECT_MAX_MS, 60_000);
        assert_eq!(OBS_HANDSHAKE_TIMEOUT_MS, 15_000);
        assert_eq!(OBS_STOP_DELAY_MS, 3_000);
        assert_eq!(OBS_SETTLE_QUIT_MS, 5_500);
        assert_eq!(OBS_EVENT_SUBSCRIPTIONS, 0);
        // 计划外（请求应答超时）：TS `REQUEST_TIMEOUT_MS`；退出收尾的等待正是它 + 500 ms
        assert_eq!(OBS_REQUEST_TIMEOUT_MS, 5_000);
        assert_eq!(OBS_SETTLE_QUIT_MS, OBS_REQUEST_TIMEOUT_MS + 500);
    }
}
