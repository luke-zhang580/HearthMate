//! OBS 自动录制。
//!
//! 传输与协议由 [`obws`] 负责：Hello (op 0) → Identify (op 1) → Identified (op 2)、
//! `StartRecord` / `StopRecord` / `GetRecordStatus` 的请求-响应对账、以及
//! v5 规范的鉴权串计算。本模块负责**策略**：非回环拒连、认证类关闭码熔断、
//! 10→60 s 指数退避 + ±15% 抖动、以及砍到三条的录像语义。
//!
//! 状态位的取舍见 [`crate::integrations`] 模块头 §2。
//!
//! # 连接口径（真机复验项）
//!
//! 1. `obws` 0.15 默认校验 OBS Studio ≥ 30.2 与 obs-websocket ^5.5；本模块只要求 obs-websocket 是 v5。
//!    为了不把老 OBS 用户挡在外面，[`connect_obs`] 显式传 `DangerousConnectConfig`
//!    跳过两处版本校验；代价是 `obws` 每次连接会打一行 "dangerous configuration is being
//!    used" 的 `warn!`。
//! 2. 一条事件都不订阅（`eventSubscriptions` = 0）。`obws` 在**关闭** `events`
//!    特性时发的就是 `EventSubscription::NONE`，所以本包不启用 `events`。
//! 3. 握手超时要罩住**整个**握手，而 `obws` 的 `ConnectConfig::connect_timeout` 只覆盖 TCP 与 WS 升级，
//!    等 Identified / GetVersion 没有超时。所以本模块在外面再罩一层 [`OBS_HANDSHAKE_TIMEOUT_MS`]，并让建连与停机
//!    命令一起 `select!`（[`connect_or_shutdown`]）——OBS 回了 Hello 之后卡住时任务不再
//!    永远挂在连接阶段，连接期间关掉集成也能立即退出。
//! 4. **`wss://` 真走 TLS**：按 scheme 选明文 / TLS。
//!    `obws` 开了 `tls` 特性，[`parse_obs_endpoint`] 把 scheme 记进 [`ObsEndpoint::tls`]，
//!    [`obs_connect_config`] 原样传给 `ConnectConfig::tls`：`wss` 只走 TLS（rustls + webpki
//!    根证书，证书须由公共 CA 签发、主机名匹配），TLS 握手失败按普通连接失败退避重试，
//!    **不会**改用明文 `ws://`；`ws` 照旧明文、不尝试 TLS。旧实现没开 `tls`，`wss` 地址被悄悄
//!    拼成 `ws://`，对端恰好也收明文时用户不知情地走了明文。
//!    obs-websocket 自身只提供 `ws://`，`wss://` 只对 TLS 反向代理后面的 OBS 有意义。
//!    TLS 用进程默认加密实现（aws-lc-rs），由 `run()` 启动时统一安装（见 [`crate::tls`]）。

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

/* ═══════════════════════════════════ 常量 ═══════════════════════════════════ */

/// 重连退避下限。
pub const OBS_RECONNECT_MIN_MS: u64 = 10_000;
/// 重连退避上限。
pub const OBS_RECONNECT_MAX_MS: u64 = 60_000;
/// 握手超时。
pub const OBS_HANDSHAKE_TIMEOUT_MS: u64 = 15_000;
/// 对局结束有结果时再等一会儿停录，给结算画面留时间。
pub const OBS_STOP_DELAY_MS: u64 = 3_000;
/// 退出时先等 OBS 停录再真正 quit。
pub const OBS_SETTLE_QUIT_MS: u64 = 5_500;
/// 状态页 / i18n：认证失败请检查密码。
pub const OBS_AUTH_FAILED_I18N: &str = "status.obsAuthFailed";
/// Identify 的事件订阅掩码。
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
/// 单条请求的应答超时（[`OBS_SETTLE_QUIT_MS`] = 它 + 500 ms）。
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

/// 认证类关闭码不可重连；1006 等异常断开仍可重连。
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

/// 是否为本机 obs-websocket 地址：仅 ws/wss + 127.0.0.0/8、localhost、::1。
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
    /// `wss://` → `true`：只走 TLS，失败也不回落明文；`ws://` → `false`
    pub tls: bool,
}

/// `ws://host:port` / `wss://host:port` → [`ObsEndpoint`]，供 `obws::Client::connect_with_config` 使用。
///
/// `obws` 只收 host + port + tls，所以这里把整条 URL 拆一次。
/// 其余 scheme、缺 host、解析不了的地址一律 `None`（调用方回 [`IntegrationError::ObsBadUrl`]）。
///
/// 端口：
/// - `ws://` 没写端口时用 [`OBS_DEFAULT_PORT`]（obs-websocket 自己的默认值）而不是 ws 的 80；
/// - `wss://` 按 scheme 默认值 443：obs-websocket 本身不提供 TLS，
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

/// Windows 上炉石进程必须在跑才允许录像；其它平台不拦。
#[must_use]
pub fn obs_process_allows_recording(
    platform: hm_domain::policy::Platform,
    hs_process_running: bool,
) -> bool {
    crate::hs_path::hs_process_allows_action(platform, hs_process_running)
}

/// 录像按「在局」算：追踪器认为在局、进程闸门放行、且不在等新对局。
#[must_use]
pub fn obs_effective_in_game(
    tracker_in_game: bool,
    process_allows_recording: bool,
    awaiting_fresh_game_state: bool,
) -> bool {
    tracker_in_game && process_allows_recording && !awaiting_fresh_game_state
}

/// 炉石已退出后清掉「等新对局」闩，避免残留状态误触发开录。
#[must_use]
pub fn obs_should_clear_awaiting_fresh(awaiting: bool, tracker_in_game: bool) -> bool {
    awaiting && !tracker_in_game
}

/// 进程探测一拍后「等新对局」闩的新值：炉石刚退出（在跑 → 不在跑）置真，其余保持。
#[must_use]
pub fn obs_awaiting_fresh_after_probe(awaiting: bool, was_running: bool, running: bool) -> bool {
    awaiting || (was_running && !running)
}

/// OBS 每拍读闩前先按 [`obs_should_clear_awaiting_fresh`] 解闩，
/// 返回解闩后的值。
pub fn settle_awaiting_fresh(latch: &mut bool, tracker_in_game: bool) -> bool {
    if obs_should_clear_awaiting_fresh(*latch, tracker_in_game) {
        *latch = false;
    }
    *latch
}

/// 闩生效期间的停录一律立刻停：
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

/// 录像动作。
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

/// 只认 `inGame` 的上下沿。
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

/// 断线重连后按实况收敛所有权。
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

/// 一拍的录像动作。
///
/// - 上下沿以 `state.last_in_game`（上一拍**已落实**的 in_game，跨重连存活）为基准：对局中断线、
///   断线期间终局，重连后第一拍照样看到 `(true, false)` 的下沿；断线期间开局同理补 `Start`；
/// - 本次连接的第一拍（`first_tick`）另补一条：本端仍拥有录像、此刻却不在对局中、又没有沿 →
///   立即停。接住随上一段连接一起丢掉的延迟停录（`stop_at` 只活在一段连接里）与发失败的 `StopRecord`；
/// - 闩生效时照旧升级为立即停（[`obs_escalate_on_latch`]）。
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

/// 从设置取出的 OBS 连接配置（[`ObsConfig::from_settings`]）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObsConfig {
    /// 对局自动联动 OBS 录制
    pub enabled: bool,
    /// OBS WebSocket 地址
    pub url: String,
    /// OBS WebSocket 密码（可空）
    pub password: String,
    /// 允许连接非本机地址（默认 false）
    pub allow_remote: bool,
}

impl ObsConfig {
    /// 从 `AppSettings` 取四个 obs* 键。空 URL 回落到出厂默认。
    #[must_use]
    pub fn from_settings(s: &hm_contract::types::AppSettings) -> Self {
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

/// 认证失败的两种成因。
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
    /// `hs.obsForeignRecording`：OBS 端有录像但不是本应用开的
    pub foreign_recording: bool,
    /// `hs.obsAuthError`：认证熔断原因
    pub auth_error: Option<ObsAuthError>,
    /// `hs.obsRemoteBlocked`：非本机地址且未 opt-in 而被拒连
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
    /// 换连接目标：本端正在录时推迟到这段录像停下再切，不截断当前这一局；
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
    /// 连接目标改了、且本端不在录（或刚停完）：立即按新目标重连，不走退避
    Retarget,
}

/// 跨连接存活的录制状态：断线只断 WebSocket，对局与 OBS 那头的录像都还在走，
/// 这些位必须活过重连。由 [`obs_task`] 持有，[`run_session`] 只在一段连接期间读写。
#[derive(Debug, Default)]
struct ObsTaskState {
    /// 本端是否拥有当前这段录像（砍剩的唯一所有权位）
    owned: bool,
    /// 上一拍**已落实**的 in_game：上下沿判定的基准。开录 / 停录失败而断线时不落实，
    /// 重连后同一条沿再判一次
    last_in_game: bool,
    /// 待生效的新连接目标：本端在录期间改了设置，等这段录像停下再切
    pending_target: Option<ObsTarget>,
}

/// 换连接目标。换了端点就是换了一台 OBS：上一台的录像不再认领（所有权绑端点），
/// 上下沿基准归零（新 OBS 上若正在对局中，下一拍按开局补开）；只换密码时两者都保留。
/// 旧目标的认证熔断提示随之作废。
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

/// OBS 自动录制集成。
///
/// 生命周期：[`start`](Self::start) / [`stop`](Self::stop) / [`status`](Self::status)。
/// 录像的上下沿判定在集成自己的 tokio 任务里按 [`OBS_RECONCILE_TICK`] 轮询
/// [`IntegrationHost::in_game`]，不需要外部每帧调用。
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
    /// - 配置与正在跑的一致 → 原地不动；
    /// - 非本机地址且未 opt-in → 停机、置 `remote_blocked` 并返回
    ///   [`IntegrationError::ObsRemoteBlocked`]；
    /// - 地址解析不出 `ws://` / `wss://` 的 host/port → 停机并返回 [`IntegrationError::ObsBadUrl`]；
    ///   `wss://` 照常起任务，只走 TLS；
    /// - 任务在跑、只是地址 / 密码变了 → 不重启任务，发 [`ObsCmd::Retarget`] 让它自己切换：
    ///   本端正在录就等这段录像停下再切（旧实现直接停任务、截断当前这一局）；
    ///   只改「允许远程」开关（地址仍放行）连命令都不发。
    ///
    /// # Errors
    ///
    /// 见上。错误只表示「这次没连上」，不影响另外两个集成。
    ///
    /// 任意线程都可调用：任务经 [`super::runtime_handle`] 投递，启动第二阶段在事件循环主线程
    /// （无 Tokio 上下文）上调用也不 panic。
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

        // 任务还活着就交给它自己切换（在录时推迟到录像停下），不重启任务
        if let Some(r) = self.running.as_mut() {
            // 目标没变、连接也好好的（只改了「允许远程」）：连命令都不发。没连上（退避中 / 认证
            // 熔断）时照发一次同目标，立即重试并清掉熔断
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
        // 状态变化转进帧：连上 / 断开 / 认证熔断 / 他人录像都要让状态页看见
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

    /// 停机并等任务收尾，最多等 `timeout`（默认
    /// [`OBS_SETTLE_QUIT_MS`]）。超时就放手，不让退出流程卡死。
    pub async fn stop_and_settle(&mut self, timeout: Duration) {
        use crate::logging::ResultExt as _;
        let Some(r) = self.running.take() else {
            self.idle = ObsStatus::default();
            return;
        };
        let _ = r.cmd.send(ObsCmd::Shutdown);
        match tokio::time::timeout(timeout, r.task).await {
            Ok(joined) => joined.warn_err("[obs] 停机时等后台任务收尾"),
            Err(_) => tracing::warn!("OBS 停机超时，放弃等待"),
        }
        self.idle = ObsStatus::default();
    }

    /// 任务在跑：退出时要不要为它拦一次。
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
/// 显式跳过 `obws` 的两处版本校验：本模块只要求 obs-websocket 是 v5，
/// 而 `obws` 0.15 要求 OBS ≥ 30.2 / 插件 ^5.5，不跳过等于把老用户挡在外面。
///
/// `timeout` 只喂给 `obws` 的 `connect_timeout`（TCP + TLS + WS 升级）；整个握手的超时由
/// [`connect_or_shutdown`] 在外面罩，TLS 路径同样被罩住、同样可被停机打断。
///
/// `wss` 走 tokio-websockets 的 `Connector::new()`（`ClientConfig::builder()`，取进程默认加密实现）：
/// 进程默认由 [`crate::tls::install_process_crypto_provider`] 在 `run()` 启动时统一装好，
/// 这里不再懒装——旧实现首连 wss 才装 ring，此后重建的 reqwest 客户端随之换栈。
async fn connect_obs(
    endpoint: &ObsEndpoint,
    password: &str,
    timeout: Duration,
) -> Result<Client, obws::error::Error> {
    Client::connect_with_config(obs_connect_config(endpoint, password, timeout)).await
}

/// 端点 → `obws` 连接配置。`tls` 只由 scheme 决定：`wss` 为真、`ws` 为假，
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

/// 一次建连的结局。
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
    /// 连接期间改了连接目标：放弃这次握手，立即按新目标重连
    Retarget(ObsTarget),
}

/// 把**整个**握手罩在 `timeout` 里，并与停机命令一起 `select!`。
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
    // 没配密码却被 4009 踢：obws 把 Identify 发出去才被踢，成因是 OBS 要密码，
    // 按 `AuthRequired` 报。
    Some(if has_password {
        ObsAuthError::AuthFailed
    } else {
        ObsAuthError::AuthRequired
    })
}

/// `WebSocketCloseCode` 的口径守卫：obws 的枚举值必须与本模块写死的三个关闭码（`OBS_CLOSE_*`）一致。
fn obws_close_code_matches_ts() -> bool {
    u16::from(WebSocketCloseCode::NotIdentified) == OBS_CLOSE_NOT_IDENTIFIED
        && u16::from(WebSocketCloseCode::AlreadyIdentified) == OBS_CLOSE_ALREADY_IDENTIFIED
        && u16::from(WebSocketCloseCode::AuthenticationFailed) == OBS_CLOSE_AUTHENTICATION_FAILED
}

/// OBS 任务主体：连接 → session → 退避重连；认证熔断则停在原地等停机或新目标。
///
/// `timings` 生产恒为 [`ObsTimings::PRODUCTION`]，单测注入短值。
/// 每次重连都用当前的 `target`：`wss` 失败后仍按 TLS 重试，不回落明文。
/// 改设置不再重启任务：[`ObsCmd::Retarget`] 在连接中 / 退避中 / 熔断中立即生效，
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
    // 连续重连失败的次数：连上或换目标时清零，每次退避前加一
    let mut failures: u32 = 0;
    // 所有权与上下沿基准提到任务作用域，跨重连存活——`run_session` 每次断线
    // 都会退出，局部变量会把「我们自己开的录像」与「断线前正在对局中」一起忘掉（旧实现重连后
    // `last_in_game` 从 false 起算，断线期间的终局下沿永远补不上，录像一直录下去）。换端点时由
    // `apply_retarget` 清零，不会串到别的 OBS。
    let mut state = ObsTaskState::default();
    loop {
        if let Some(next) = state.pending_target.take() {
            apply_retarget(&mut target, &mut state, next, &status);
            failures = 0;
        }
        let connecting = connect_obs(&target.endpoint, &target.password, timings.handshake);
        let reconnect_now = match connect_or_shutdown(connecting, timings.handshake, &mut cmd).await
        {
            // 连接期间收到停机——还没连上，也就没有要收尾的录像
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
                failures = 0;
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
        failures = failures.saturating_add(1);
        // 指数退避，上限 60 s（抖动只作用于本次等待，不抬高上限）
        let wait =
            hm_data::backoff::doubling_ms(timings.reconnect_min_ms, failures, OBS_RECONNECT_MAX_MS);
        let delay = hm_data::backoff::jitter_ms(wait, rand::random::<f64>());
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
    }
}

/// 一次连上之后：先按实况对账所有权，再跑会话；会话结束（断线 / 停机 / 换目标）
/// 时撤掉「已连接」与他人录像提示。
///
/// 首条对账请求失败（obws 报错或应答超时）与会话中任何一条请求失败同口径：按断线处理、退避重连，
/// **不动所有权**，也不置「已连接」。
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
            // 这条请求超时正是 OBS 过载时的常态。旧实现把失败当成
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
/// `state`（所有权位 + 上下沿基准）由调用方（[`obs_task`]）持有并跨重连存活：
/// 本函数只在这一段连接期间读写它，断线退出时把当前值留给调用方，重连前先按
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
    // 本次连接的第一拍
    let mut first_tick = true;

    let mut tick = tokio::time::interval(OBS_RECONCILE_TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut poll = tokio::time::interval(timings.status_poll);
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        // 改过的连接目标在本端不在录时生效——没在录就是收到当下，在录就是这段录像停下之后
        if state.pending_target.is_some() && !state.owned {
            return SessionExit::Retarget;
        }
        // `stop_at` 为空时给一个远期的 deadline，让 select 分支形状保持一致
        let stop_deadline = stop_at.unwrap_or_else(|| Instant::now() + Duration::from_secs(3600));
        tokio::select! {
            // 停机优先——与首拍 tick 同时就绪时不再随机挑一个先跑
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
                    // 退出前 best-effort 停掉本端开的录像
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
                // 闩的读取（含「不在对局中就解闩」）由宿主做
                let awaiting = host.awaiting_fresh_game_state();
                let in_game = obs_effective_in_game(
                    host.in_game(),
                    obs_process_allows_recording(
                        hm_domain::policy::Platform::current(),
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
                // 动作落实之后才记下这一拍：开录 / 停录失败而断线时，重连后同一条沿再判一次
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
/// 不打断）；不在录 → 所有权作废、撤提示。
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
#[path = "obs_tests.rs"]
mod tests;
