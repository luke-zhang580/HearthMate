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
//! 4. **不支持 `wss://`**（IR-D-14）：`obws` 以 `default-features = false` 编译、没开 `tls`，
//!    拼出来的永远是 `ws://`——`wss` 地址若照常放行，要么握手永远失败、无限退避，要么对端恰好
//!    也收明文，用户不知情地走了明文。[`parse_obs_endpoint`] 因此拒绝 `wss`（`ObsBadUrl`，
//!    设置页的 `settings.obsHint` 写明只支持 `ws://`）。

use std::{sync::Arc, time::Duration};

use base64::Engine as _;
use obws::{
    client::{ConnectConfig, DangerousConnectConfig},
    responses::WebSocketCloseCode,
    Client,
};
use sha2::{Digest, Sha256};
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

/// 按 obs-websocket v5 计算 `Identify.authentication` 字符串（`obs.ts:16 obsAuthString`）。
///
/// ```text
/// secret         = base64(sha256(password + salt))
/// authentication = base64(sha256(secret + challenge))
/// ```
///
/// sha256 输出为原始二进制再 Base64；`password` / `salt` / `challenge` 按 UTF-8 拼接。
///
/// 生产路径上这一步由 `obws` 的 `create_auth_response` 做（算法同上）。本函数保留
/// 是因为它是**协议一致性的可执行规格**：`obsAuth.test.ts:41-66` 的三组官方向量
/// 在 [`tests`] 里逐字照抄，`obws` 换实现或升级导致口径漂移时这里先红。
#[must_use]
pub fn obs_auth_string(password: &str, salt: &str, challenge: &str) -> String {
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut hasher = Sha256::new();
    hasher.update(password.as_bytes());
    hasher.update(salt.as_bytes());
    let secret = b64.encode(hasher.finalize_reset());
    hasher.update(secret.as_bytes());
    hasher.update(challenge.as_bytes());
    b64.encode(hasher.finalize())
}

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

/// `ws://host:port` → `(host, port)`，供 `obws::Client::connect` 使用。
///
/// TS 侧把整条 URL 交给 `new WebSocket(url)`；`obws` 只收 host + port，所以这里拆一次。
/// 没写端口时用 [`OBS_DEFAULT_PORT`]（obs-websocket 的默认值）而不是 ws 的 80。
///
/// **只收 `ws://`**（IR-D-14）：`obws` 没开 `tls` 特性，`wss://` 会被悄悄降成明文 `ws://`，
/// 这里直接拒绝（调用方回 [`IntegrationError::ObsBadUrl`]），不在用户不知情时走明文。
#[must_use]
pub fn parse_obs_endpoint(raw: &str) -> Option<(String, u16)> {
    let u = url::Url::parse(raw.trim()).ok()?;
    if u.scheme() != "ws" {
        return None;
    }
    let host = u.host_str()?.to_owned();
    if host.is_empty() {
        return None;
    }
    Some((host, u.port().unwrap_or(OBS_DEFAULT_PORT)))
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
#[must_use]
pub fn obs_should_hold_quit(already_settled: bool, has_client: bool) -> bool {
    !already_settled && has_client
}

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

/// 发给 OBS 任务的命令。
#[derive(Debug)]
enum ObsCmd {
    /// 优雅停机：本端开的录像先停掉再断线
    Shutdown,
}

/// 一次 session 的退出原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionExit {
    /// 收到 [`ObsCmd::Shutdown`] 或命令通道关闭
    Shutdown,
    /// 与 OBS 的连接出问题，走重连
    Disconnected,
}

#[derive(Debug)]
struct Running {
    cfg: ObsConfig,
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
    /// - 地址解析不出 host/port → [`IntegrationError::ObsBadUrl`]。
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
        self.stop();

        if !cfg.allow_remote && !is_loopback_obs_url(&cfg.url) {
            tracing::warn!(url = %cfg.url, "OBS 非本机地址被拒连（需显式打开 obsAllowRemote）");
            self.idle = ObsStatus {
                remote_blocked: true,
                ..ObsStatus::default()
            };
            return Err(IntegrationError::ObsRemoteBlocked(cfg.url.clone()));
        }
        let Some((obs_host, port)) = parse_obs_endpoint(&cfg.url) else {
            return Err(IntegrationError::ObsBadUrl(cfg.url.clone()));
        };

        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let (status_tx, status_rx) = watch::channel(ObsStatus::default());
        // 状态变化转进帧（C1-01）：连上 / 断开 / 认证熔断 / 他人录像都要让状态页看见
        super::spawn_status_forwarder(status_rx.clone(), host);
        let task = super::runtime_handle().spawn(obs_task(
            obs_host,
            port,
            cfg.password.clone(),
            Arc::clone(host),
            status_tx,
            cmd_rx,
            Duration::from_millis(OBS_HANDSHAKE_TIMEOUT_MS),
        ));
        self.idle = ObsStatus::default();
        self.running = Some(Running {
            cfg: cfg.clone(),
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
/// `timeout` 只喂给 `obws` 的 `connect_timeout`（TCP + WS 升级）；整个握手的超时由
/// [`connect_or_shutdown`] 在外面罩（IR-D-13）。
async fn connect_obs(
    host: &str,
    port: u16,
    password: &str,
    timeout: Duration,
) -> Result<Client, obws::error::Error> {
    Client::connect_with_config(ConnectConfig {
        host,
        port,
        password: (!password.is_empty()).then_some(password),
        // `events` 特性未启用时 obws 自己发 EventSubscription::NONE（= OBS_EVENT_SUBSCRIPTIONS）
        event_subscriptions: None,
        broadcast_capacity: obws::client::DEFAULT_BROADCAST_CAPACITY,
        connect_timeout: timeout,
        dangerous: Some(DangerousConnectConfig {
            skip_studio_version_check: true,
            skip_websocket_version_check: true,
        }),
    })
    .await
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
        _ = cmd.recv() => ConnectOutcome::Shutdown,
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

/// OBS 任务主体：连接 → session → 退避重连；认证熔断则停在原地等停机。
///
/// `handshake_timeout` 生产恒为 [`OBS_HANDSHAKE_TIMEOUT_MS`]，单测注入短值。
async fn obs_task(
    host_name: String,
    port: u16,
    password: String,
    host: Arc<dyn IntegrationHost>,
    status: watch::Sender<ObsStatus>,
    mut cmd: mpsc::UnboundedReceiver<ObsCmd>,
    handshake_timeout: Duration,
) {
    debug_assert!(
        obws_close_code_matches_ts(),
        "obws 的关闭码与 TS 口径不一致"
    );
    let mut backoff = OBS_RECONNECT_MIN_MS;
    // IR-D-08：所有权提到任务作用域，跨重连存活——`run_session` 每次断线都会退出，
    // 局部变量会把「我们自己开的录像」的记忆一起丢掉。端点变化时整个任务重启
    // （见 `ObsIntegration::start`），所有权天然不会串到别的端点。
    let mut owned = false;
    loop {
        let connecting = connect_obs(&host_name, port, &password, handshake_timeout);
        match connect_or_shutdown(connecting, handshake_timeout, &mut cmd).await {
            // IR-D-13：连接期间收到停机——还没连上，也就没有要收尾的录像
            ConnectOutcome::Shutdown => return,
            ConnectOutcome::TimedOut => {
                tracing::warn!("OBS 握手超时（等不到 Identified / GetVersion），退避后重试");
            }
            ConnectOutcome::Connected(client) => {
                backoff = OBS_RECONNECT_MIN_MS;
                // 断线期间没法观察对端：重连后先按实况对一次账，而不是简单清零——
                // 如果 OBS 那头其实还在录（掉线只是 WS 抖动），这段录像仍然是我们的。
                let active = match client.recording().status().await {
                    Ok(st) => st.active,
                    Err(e) => {
                        tracing::warn!(error = %e, "OBS 重连后查录像状态失败，按未拥有处理");
                        false
                    }
                };
                let (next_owned, foreign) = reconcile_after_reconnect(owned, active);
                owned = next_owned;
                status.send_modify(|s| {
                    s.connected = true;
                    s.auth_error = None;
                    s.foreign_recording = foreign;
                });
                let exit = run_session(&client, &host, &status, &mut cmd, &mut owned).await;
                // 断线后无法观察对端录像状态：不保留可能过时的他人录像提示
                // （`owned` 本身留着——下次重连按上面的收敛逻辑重新对账）
                status.send_modify(|s| {
                    s.connected = false;
                    s.foreign_recording = false;
                });
                if exit == SessionExit::Shutdown {
                    return;
                }
            }
            ConnectOutcome::Failed(err) => {
                if let Some(reason) = classify_auth_error(&err, !password.is_empty()) {
                    tracing::warn!(?reason, "OBS 认证失败，停止重连（改密码后会重建连接）");
                    status.send_modify(|s| {
                        s.connected = false;
                        s.foreign_recording = false;
                        s.auth_error = Some(reason);
                    });
                    // 熔断：无限重连只会 10/20/40/60 s 循环打服务端。等外层 start() 重建任务。
                    let _ = cmd.recv().await;
                    return;
                }
                tracing::warn!(error = %err, "OBS 连接失败，退避后重试");
            }
        }
        let delay = apply_reconnect_jitter(backoff, rand::random::<f64>());
        tokio::select! {
            () = tokio::time::sleep(Duration::from_millis(delay)) => {}
            _ = cmd.recv() => return,
        }
        // 指数退避，上限 60 s（抖动只作用于本次等待，不抬高上限）
        backoff = (backoff * 2).min(OBS_RECONNECT_MAX_MS);
    }
}

/// 已连接期间的主循环：按节拍判上下沿，按较慢的节拍对账录像实况。
///
/// `owned`（本端是否拥有当前这段录像，砍剩的唯一所有权位）由调用方
/// （[`obs_task`]）持有并跨重连存活（IR-D-08）：本函数只在这一段连接期间读写它，
/// 断线退出时把当前值留给调用方，重连前先按 [`reconcile_after_reconnect`] 收敛。
async fn run_session(
    client: &Client,
    host: &Arc<dyn IntegrationHost>,
    status: &watch::Sender<ObsStatus>,
    cmd: &mut mpsc::UnboundedReceiver<ObsCmd>,
    owned: &mut bool,
) -> SessionExit {
    let mut last_in_game = false;
    let mut stop_at: Option<Instant> = None;

    let mut tick = tokio::time::interval(OBS_RECONCILE_TICK);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut poll = tokio::time::interval(OBS_STATUS_POLL);
    poll.set_missed_tick_behavior(MissedTickBehavior::Delay);

    loop {
        // `stop_at` 为空时给一个远期的 deadline，让 select 分支形状保持一致
        let stop_deadline = stop_at.unwrap_or_else(|| Instant::now() + Duration::from_secs(3600));
        tokio::select! {
            // IR-D-13：停机优先——与首拍 tick 同时就绪时不再随机挑一个先跑
            biased;
            _ = cmd.recv() => {
                if *owned {
                    // 退出前 best-effort 停掉本端开的录像（TS settleAndDisconnect 的核心）
                    if let Err(e) = client.recording().stop().await {
                        tracing::warn!(error = %e, "退出前停止 OBS 录像失败");
                    }
                }
                return SessionExit::Shutdown;
            }
            () = tokio::time::sleep_until(stop_deadline), if stop_at.is_some() => {
                stop_at = None;
                if stop_recording(client, owned, status).await.is_err() {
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
                let action = obs_escalate_on_latch(
                    obs_record_transition(last_in_game, in_game, host.game_has_result()),
                    awaiting,
                    stop_at.is_some(),
                );
                last_in_game = in_game;
                match action {
                    ObsRecordAction::Start => {
                        stop_at = None;
                        if start_recording(client, owned, status).await.is_err() {
                            return SessionExit::Disconnected;
                        }
                    }
                    ObsRecordAction::StopDelayed => {
                        stop_at = Some(Instant::now() + Duration::from_millis(OBS_STOP_DELAY_MS));
                    }
                    ObsRecordAction::StopNow => {
                        stop_at = None;
                        if stop_recording(client, owned, status).await.is_err() {
                            return SessionExit::Disconnected;
                        }
                    }
                    ObsRecordAction::None => {}
                }
            }
            _ = poll.tick() => {
                match client.recording().status().await {
                    Ok(st) => {
                        if st.active {
                            // 想录但正在跑的录像不是本端启动的：不认领 / 不打断，只置提示位（P3-28）
                            status.send_if_modified(|s| {
                                let next = !*owned;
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
                    Err(e) => {
                        tracing::warn!(error = %e, "OBS GetRecordStatus 失败，按断线处理");
                        return SessionExit::Disconnected;
                    }
                }
            }
        }
    }
}

/// 开局开录：他人已在录就**不认领、不打断**，只置提示位。
async fn start_recording(
    client: &Client,
    owned: &mut bool,
    status: &watch::Sender<ObsStatus>,
) -> Result<(), ()> {
    let active = match client.recording().status().await {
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
    match client.recording().start().await {
        Ok(()) => {
            *owned = true;
            status.send_modify(|s| s.foreign_recording = false);
            Ok(())
        }
        Err(e) => {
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
) -> Result<(), ()> {
    if !*owned {
        return Ok(());
    }
    match client.recording().stop().await {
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
        apply_reconnect_jitter, connect_or_shutdown, is_loopback_obs_url, obs_auth_string,
        obs_awaiting_fresh_after_probe, obs_close_is_fatal_auth, obs_effective_in_game,
        obs_escalate_on_latch, obs_process_allows_recording, obs_record_transition,
        obs_should_clear_awaiting_fresh, obs_task, obws_close_code_matches_ts, parse_obs_endpoint,
        reconcile_after_reconnect, settle_awaiting_fresh, ConnectOutcome, ObsCmd, ObsConfig,
        ObsIntegration, ObsRecordAction, ObsStatus, OBS_AUTH_FAILED_I18N,
        OBS_CLOSE_ALREADY_IDENTIFIED, OBS_CLOSE_AUTHENTICATION_FAILED, OBS_DEFAULT_PORT,
        OBS_EVENT_SUBSCRIPTIONS, OBS_HANDSHAKE_TIMEOUT_MS, OBS_RECONNECT_MAX_MS,
        OBS_RECONNECT_MIN_MS, OBS_SETTLE_QUIT_MS, OBS_STOP_DELAY_MS,
    };

    /// `obsAuth.test.ts:41` —— 简单向量（期望值由 node:crypto 预计算）。
    #[test]
    fn auth_vector_simple() {
        assert_eq!(
            obs_auth_string("test", "salt", "challenge"),
            "e8+6Scly80/OsQGEYK6+RY6JrukPbvA3qve+QIjpdno="
        );
    }

    /// `obsAuth.test.ts:52` —— obs-websocket 协议文档示例盐 / 挑战。
    #[test]
    fn auth_vector_protocol_doc() {
        assert_eq!(
            obs_auth_string(
                "supersecretpassword",
                "lM1GncleQOaCu9lT1yeUZhFYnqhsLLP1G5lAGo3ixaI=",
                "+IxH4CnCiqpX1rM9scsNynZzbOe4KhDeYcTNS3PDaeY=",
            ),
            "1Ct943GAT+6YQUUX47Ia/ncufilbe6+oD6lY+5kaCu4="
        );
    }

    /// `obsAuth.test.ts:62` —— 空密码仍按规范哈希。
    #[test]
    fn auth_vector_empty_password() {
        assert_eq!(
            obs_auth_string("", "s", "c"),
            "kmEaZ9AUg7cRF07bRxvHT8JbwCU8B7877A/FP6woVNY="
        );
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

    #[test]
    fn endpoint_parsing() {
        assert_eq!(
            parse_obs_endpoint("ws://127.0.0.1:4455"),
            Some(("127.0.0.1".to_owned(), 4455))
        );
        // 没写端口时用 obs-websocket 的默认 4455，而不是 ws 的 80
        assert_eq!(
            parse_obs_endpoint("ws://127.0.0.1"),
            Some(("127.0.0.1".to_owned(), OBS_DEFAULT_PORT))
        );
        assert_eq!(
            parse_obs_endpoint("ws://[::1]:4455"),
            Some(("[::1]".to_owned(), 4455))
        );
        assert_eq!(parse_obs_endpoint("http://127.0.0.1:4455"), None);
        assert_eq!(parse_obs_endpoint("nonsense"), None);
    }

    /// IR-D-14：`obws` 没开 `tls` 特性，`wss://` 会被悄悄拼成明文 `ws://`。解析直接拒绝，
    /// `start()` 回 `ObsBadUrl`（本机 wss 与 opt-in 的远程 wss 都一样），不在用户不知情时走明文。
    #[tokio::test]
    async fn wss_is_rejected_instead_of_silently_downgraded() {
        assert_eq!(parse_obs_endpoint("wss://h:4455"), None);
        assert_eq!(parse_obs_endpoint("wss://127.0.0.1:4455"), None);
        assert_eq!(parse_obs_endpoint("WSS://127.0.0.1:4455"), None);
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let mut obs = ObsIntegration::default();
        for (url, allow_remote) in [
            ("wss://127.0.0.1:4455", false),
            ("wss://obs.lan:4455", true),
        ] {
            let err = obs
                .start(
                    &ObsConfig {
                        enabled: true,
                        url: url.to_owned(),
                        password: "pw".to_owned(),
                        allow_remote,
                    },
                    &host,
                )
                .expect_err("wss 不支持");
            assert!(
                matches!(&err, IntegrationError::ObsBadUrl(u) if u == url),
                "{url}：{err:?}"
            );
            assert!(!obs.is_running(), "{url}：不得起任务");
        }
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
            "127.0.0.1".to_owned(),
            port,
            String::new(),
            host,
            status_tx,
            cmd_rx,
            Duration::from_secs(60),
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
    }
}
