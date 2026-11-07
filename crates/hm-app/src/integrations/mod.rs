//! # 外部集成：OBS 录像 / Twitch 聊天机器人 / OBS 浏览器源 HTTP 覆盖页 / 主播模式脱敏 / 密钥存储
//!
//! 对应 TS 的 `archive/electron-ts:src/main/{obs,twitchBot,httpOverlay,mainIntegrations,streamerMode}.ts`
//! 与 `src/shared/streamer.ts`（现行模块划分见 `docs/rust/00-架构与阶段.md` §3 的 `hm-app::integrations` 一行）。
//!
//! ## 1. TS → Rust 对应表
//!
//! | TS 符号（文件:导出） | Rust 对应 | 备注 |
//! | --- | --- | --- |
//! | `obs.ts:obsAuthString` | `obws` 内部的 Identify 鉴权 | 本端不再自算 |
//! | `obs.ts:obsCloseIsFatalAuth` / `OBS_CLOSE_*` | [`obs::obs_close_is_fatal_auth`] | 4007 / 4008 / 4009 熔断 |
//! | `obs.ts:applyReconnectJitter` | [`hm_data::backoff::jitter_ms`] | ±15% |
//! | `obs.ts:isLoopbackObsUrl` | [`obs::is_loopback_obs_url`] | ws/wss + 127.0.0.0/8 / localhost / ::1 |
//! | `obs.ts:obsClientConfigFromSettings` | [`obs::ObsConfig::from_settings`] | |
//! | `obs.ts:obsEffectiveInGame` / `obsShouldClearAwaitingFresh` | [`obs::obs_effective_in_game`] / [`obs::obs_should_clear_awaiting_fresh`] | |
//! | `obs.ts:obsRecordTransition` + `obsRecordShould*` | [`obs::obs_record_transition`] + [`obs::ObsRecordAction`] | |
//! | `obs.ts:ObsClient` | [`obs::ObsIntegration`] | 状态位按审阅建议砍半，见 §2 |
//! | `twitchBot.ts:parseIrcLine` | [`twitch::parse_irc_line`] | |
//! | `twitchBot.ts:takeIrcLines` | [`twitch::take_irc_lines`] | 64 KiB 无换行上限 |
//! | `twitchBot.ts:normalizeIrcName` / `normalizeOauthToken` | [`twitch::normalize_irc_name`] / [`twitch::normalize_oauth_token`] | 入站白名单 `^[a-z0-9_]{1,25}$` |
//! | `twitchBot.ts:sanitizeOutboundMessage` | [`twitch::sanitize_outbound_message`] | 出站剥 CR/LF，截断 400 |
//! | `twitchBot.ts:twitchReplyFormat` | [`twitch::twitch_reply_format`] | `{w}` / `{l}` 占位 |
//! | `twitchBot.ts:twitchNextReconnectDelay` | [`twitch::TwitchBackoff`] | 10 s → 5 min + 抖动 |
//! | `twitchBot.ts:twitchDeckShare` | [`twitch::twitch_deck_share`] | 只透出卡组名 + 卡组码 |
//! | `twitchBot.ts:TwitchBot` | [`twitch::TwitchIntegration`] | 手写最小 IRC，见 §3 |
//! | `httpOverlay.ts:isAllowedHostHeader` | [`http_overlay::is_allowed_host_header`] | 防 DNS rebinding |
//! | `httpOverlay.ts:httpOverlayListenPort` | [`http_overlay::http_overlay_listen_port`] | 非法 / 越界回退 9666 |
//! | `httpOverlay.ts:buildDeckHtml` / `escapeHtml` | [`http_overlay::build_deck_html`] / [`http_overlay::escape_html`] | HTML/CSS/JS 模板整段搬 |
//! | `httpOverlay.ts:deckToOverlayJson` | [`http_overlay::OverlayDeckJson::from_deck_vm`] | |
//! | `httpOverlay.ts:HttpOverlayServer` | [`http_overlay::HttpOverlayIntegration`] | `axum` |
//! | `mainIntegrations.ts:encryptSecretForDisk` / `decryptSecretFromDisk` | [`crate::secrets`] 整模块 | `safeStorage` → `keyring`，见 §4 |
//! | `streamerMode.ts` + `shared/streamer.ts` | [`streamer`] 整模块 | 纯函数 |
//!
//! 未搬（属于别的包）：`mainIntegrations.ts` 里的 `MemoryReaderService` 编排（→ `hm-memory` /
//! `app.rs` / `ipc`）、`applyNetworkFetch` / `applyProxySettings`（→ `hm-data::net`）、
//! `applyPendingSidecarEnrichment` / `applyMemoryArenaDeckFromReader`（→ `stores.rs` / `memory.rs`）。
//!
//! ## 2. 砍掉的 OBS 状态位清单
//!
//! 审阅结论：`archive/electron-ts:src/main/obs.ts` 的 `ObsClient` 为了「端点迁移期间不丢录像所有权」堆了
//! 一套跨连接的多版本状态机，实际只服务三条用户可见语义。本移植**只保留**：
//!
//! 1. **开局开录**（`inGame` 上沿 → `StartRecord`）；
//! 2. **终局停录**（`inGame` 下沿 → `StopRecord`；有结果时延后 [`obs::OBS_STOP_DELAY_MS`]）；
//! 3. **我们开的才停**（`owned` 为真才发 `StopRecord`；他人录像只置提示位不打断）。
//!
//! 逐条砍掉的 TS 字段 / 机制（`archive/electron-ts:src/main/obs.ts` 行号为 d4448bb 时的位置）：
//!
//! | TS 字段 / 机制 | 行 | 砍掉的理由 |
//! | --- | --- | --- |
//! | `recordingIntentGeneration` | 193 | 只用来让端点迁移不覆盖更新的意图；迁移已砍，意图退化为单一 `desired` 布尔 |
//! | `recordingIntentBlocked` | 195 | 退出收尾期拒新 `StartRecord`；改为 `stop()` 直接结束任务，任务结束后没有消费者 |
//! | `recordingStarting` | 199 | `StartRecord` 响应可能随断线丢失时的「半所有权」；`obws` 的请求在断线时直接 `Err`。所有权与上下沿基准跨重连保留，重连后先按 `GetRecordStatus` 实况收敛所有权（IR-D-08），第一拍再按「此刻是否应在录」补断线期间错过的沿（IR2-J-04，TS 的 `desiredRecording` 收敛同口径） |
//! | `recordingStartingStopAttempts` | 201 | 上条的有界收敛计数，随之消失 |
//! | `recordingEndpoint` | 202 | 所有权绑端点：换端点时（`obs::apply_retarget`）所有权与上下沿基准清零 |
//! | `endpointMigration` + `deferConfiguration` + `deferredConfigureTimer` | 204 / 340 / 211 | 「把本应用的录像从旧端点迁到新端点」不做。改设置（地址 / 密码）不重启任务、发 `Retarget` 给它：本端正在录就等这段录像停下再切（IR2-J-14，口径 ①「在录时推迟重建」），没在录立即切；只改「允许远程」连命令都不发 |
//! | `configureChain` + `configureGeneration` | 209 / 210 | 串行化 configure 的链式 Promise；Rust 侧 configure 是发一条命令给单个任务，天然串行 |
//! | `reconcilePromise` / `reconcileRequested` / `scheduleRecordingReconcile` | 206 / 207 / 208 | 重入保护与失败重试；对账改为任务主循环里固定节拍（[`obs::OBS_RECONCILE_TICK`]）的一次 `GetRecordStatus`，无重入可能 |
//! | `settleAndDisconnect` / `orderedStop` | 454 / 467 | 退出前抢在 `StartRecord` 之后插入有序 `StopRecord`；改为 `stop()` 里一次 best-effort `StopRecord` + 超时 |
//! | `obsShouldHoldQuit` / `obsHoldQuitShouldBlock` | 165 / 160 | 退出流程的 `preventDefault`，属于窗口/生命周期，归 `app.rs` |
//!
//! 保留但换实现：握手超时（`obws` 的 `connect_timeout`）、认证熔断（`obws` 的
//! `HandshakeError::ConnectionClosed` 带的 4007/4008/4009）、非回环拒连、
//! 10→60 s 退避 + 抖动、他人录像提示位 `foreign_recording`。
//!
//! ## 3. Twitch 令牌过期口径
//!
//! Twitch 的 OAuth 聊天令牌会过期（用户撤权、密码更改、或 implicit 授权到期）。过期后
//! 服务端在 `PASS`/`NICK` 之后回 `:tmi.twitch.tv NOTICE * :Login authentication failed`
//! 而**不是**关闭 TCP 连接，因此：
//!
//! - 收到 [`twitch::IrcLine::AuthFail`] 即认定令牌不可用：**停止重连**（`auth_failed` 置位），
//!   原文截断 200 字符后经 [`twitch::TwitchStatus::auth_error`] 透到状态页
//!   （`AppState.hs.twitchAuthError`，i18n `status.twitchAuthFailed`）。继续重连只会再次
//!   失败并可能触发 Twitch 侧限流。
//! - **复活路径是设置里的令牌变了**：`start()` 收到与当前不同的 `channel`/`oauth`/`nick`
//!   即清空 `auth_failed` 与 `auth_error` 并重新连接（TS `sync()` 同语义）。令牌可以是用户手工粘贴的，
//!   也可以是下面的 Device Code 授权 / 续期写进来的——两者都经设置写入，走同一条路径。
//! - **令牌获取与续期**（r15 外部审阅 U6，[`twitch_auth`]）：设置页「连接 Twitch」走 OAuth Device Code
//!   授权（公开客户端，只要构建时注入的 `HM_TWITCH_CLIENT_ID`，**不要** client secret），拿到的令牌经
//!   宿主写设置（`crate::context::write_host_settings`，副作用经 ipc 注册的钩子跑）落 `twitchOauth`，refresh token 与到期时刻进
//!   集成密钥库（[`crate::secrets::KEY_TWITCH_REFRESH`]）；续期线程到期前 15 分钟用 refresh token 换新令牌。
//!   用户手工换过令牌（指纹对不上）或授权被撤销时丢弃续期记录，回到上一条的「停重连、等用户改设置」。
//!   没配应用 ID 的构建不发任何请求，只剩手工粘贴。仍不用 `twitch-irc` 的 `refreshing-token-*` 特性
//!   （它要 client secret）。
//! - 令牌只在内存与密钥库（[`crate::secrets`]）里是明文，出站只出现在 `PASS` 行；日志与
//!   状态广播一律不带令牌（`AppSettings.twitchOauth` 的脱敏由设置页 `redactedSettings` 负责）。
//!
//! ## 4. 为什么 Twitch 不用 `twitch-irc` crate
//!
//! `twitch-irc` 6.1.2 的默认传输是 `transport-tcp-native-tls`（openssl），换 rustls 要
//! 打开 `transport-tcp-rustls-webpki-roots`，此时它额外拉进 `chrono` / `itertools` /
//! `async-trait` 等一串本包用不到的依赖；更要紧的是它自带的 `TwitchIRCClient` 把
//! **重连、限流与登录失败处理**都包在内部，而本移植必须复现 TS 的三条语义：
//! 登录失败即停止重连（crate 会一直重连）、入站昵称/频道走白名单而非修补、
//! 每命令 10 s 冷却。把这些语义套在 crate 的内部循环外面，代码量与直接手写
//! 一个只做 `PASS/NICK/JOIN/PING/PONG/PRIVMSG` 的行解析器相当，却多一层不可控。
//!
//! 因此 [`twitch`] 直接用 `tokio-rustls` + `webpki-roots` 建 TLS，行解析是本模块自己的
//! [`twitch::parse_irc_line`]（与 TS 逐分支对应，单测覆盖）。
//!
//! ## 5. 生命周期
//!
//! 三个集成都是 `start(settings, host) / stop() / status()` 三件套，由 `app.rs` 的
//! `AppContext` 持有并在设置变更时重新 `start`。真值经 [`IntegrationHost`] 注入：
//! 本模块给 trait 与桩实现；真值由 [`host`] 接到引擎与 `Stores`。

#![deny(unsafe_code)]

use hm_core::types::DeckVM;

pub mod host;
pub mod http_overlay;
pub mod obs;
pub mod streamer;
pub mod twitch;
pub mod twitch_auth;

// 密钥存储已提到顶层 `crate::secrets`（WP-2C W2 / P2-3，切法 B8；W3 调用点全部直引后旧路径垫片已删）。

/// 今日战绩（`archive/electron-ts:src/main/matchRecord.ts:todayRecordFrom` 的返回形状 `{ w, l }`，
/// IR-H2-04 起另带战棋名次）。
///
/// Twitch 的 `!wr` 用它作 `{w}` / `{l}` 的替换值；只打了战棋 / 混打时另说战棋名次
/// （[`twitch::wr_reply`]）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WinrateSummary {
    /// 今日胜场（只数非战棋）
    pub w: i64,
    /// 今日负场（只数非战棋）
    pub l: i64,
    /// 今日非战棋局数（任意结果）：区分「一局没打」与「只打了战棋」
    pub games: i64,
    /// 今日战棋单人（前四）
    pub bg: hm_data::matches::record::TodayBgRecord,
    /// 今日战棋 Duo（前二）
    pub bg_duo: hm_data::matches::record::TodayBgRecord,
}

impl From<hm_data::matches::record::TodayRecord> for WinrateSummary {
    fn from(t: hm_data::matches::record::TodayRecord) -> Self {
        WinrateSummary {
            w: t.w,
            l: t.l,
            games: t.games,
            bg: t.bg,
            bg_duo: t.bg_duo,
        }
    }
}

/// 集成读取应用状态的唯一入口。
///
/// TS 侧这些值是 `mainIntegrations.ts` 里对 `AppContext` 的直接字段访问
/// （`ctx.tracker?.deckVM()` / `todayRecordFrom(ctx.matches.list())` /
/// `gameIsInProgress(ctx.tracker?.gameVM())`）。Rust 侧收敛成一个 trait：
///
/// - 本包不依赖 hm-core 的 tracker，也不依赖 hm-data 的战绩库；
/// - 集成任务在自己的 tokio 任务里跑，需要 `Send + Sync + 'static`；
/// - 单测可以塞一个固定值的假实现。
///
/// 装配由 hm-app 的 `integrations::host` 做：实现本 trait 后以 `Arc<dyn IntegrationHost>` 注入。
///
/// # 方法表
///
/// | 方法 | TS 出处 | 默认实现 | 用在哪 |
/// | --- | --- | --- | --- |
/// | [`deck_vm`](IntegrationHost::deck_vm) | `ctx.tracker?.deckVM()` | 无（必须实现） | Twitch `!deck`、HTTP 覆盖页 `/deck` 与 `/deck.json` |
/// | [`winrate_summary`](IntegrationHost::winrate_summary) | `todayRecordFrom(ctx.matches.list())` | 无（必须实现） | Twitch `!wr` |
/// | [`in_game`](IntegrationHost::in_game) | `gameIsInProgress(ctx.tracker?.gameVM())` | 无（必须实现） | OBS 开录 / 停录的上下沿 |
/// | [`game_has_result`](IntegrationHost::game_has_result) | `gameHasResult(game)` | `false` | 终局有结果时延后 3 s 停录 |
/// | [`hs_process_running`](IntegrationHost::hs_process_running) | `ctx.hsProcessRunning` | `true` | Windows 上炉石没在跑就不许开录 |
/// | [`awaiting_fresh_game_state`](IntegrationHost::awaiting_fresh_game_state) | `ctx.obsAwaitingFreshGameState` | `false` | 重连后等新对局，避免残留状态误开录 |
/// | [`text`](IntegrationHost::text) | `ctx.i18n.t(key, fallback)` | 返回 `fallback` | Twitch 回复文案走 locales（A-29） |
///
/// 带默认实现的四条是为了让桩实现与单测只写前三条；[`host`] 必须逐条接真值，
/// 否则 `hsProcessRunning` 恒真会让「炉石没开也录像」回归。
pub trait IntegrationHost: std::fmt::Debug + Send + Sync + 'static {
    /// 当前我方卡组面板；无对局 / 无卡组时 `None`。
    fn deck_vm(&self) -> Option<DeckVM>;

    /// 今日战绩（本地日历日）。
    fn winrate_summary(&self) -> WinrateSummary;

    /// 追踪器认为正处于对局中。
    fn in_game(&self) -> bool;

    /// 本局已有结果（胜 / 负 / 平）。
    ///
    /// 这条与下面三条**没有默认实现**（A10）：每个宿主都得逐条写——`hs_process_running` 若有
    /// 「恒真」默认，真实现漏写就等于「炉石没开也录像」回归，漏写现在直接编不过。
    fn game_has_result(&self) -> bool;

    /// 炉石进程在跑（`hsPath.ts:hsProcessAllowsAction` 的输入之一）。
    fn hs_process_running(&self) -> bool;

    /// 正在等一帧全新的对局状态（重连 / 冷启动后的闩）。
    fn awaiting_fresh_game_state(&self) -> bool;

    /// i18n 取串；缺 key 时回退 `fallback`（TS `ctx.i18n.t(key, fallback)`）。
    fn text(&self, key: &str, fallback: &str) -> String;

    /// 某个集成的状态变了（连上 / 断开 / 认证熔断 / 他人录像…，C1-01）。
    ///
    /// 由集成任务旁挂的转发任务（[`forward_status_changes`]）在状态 `watch` 每次变化时调用，
    /// **不在** [`host::IntegrationsState`] 锁内——真实现据此把新状态发布进帧并广播。
    /// 默认空实现：桩与单测不关心。
    fn status_changed(&self) {}
}

/// 旁挂在集成任务上的状态转发（C1-01）：状态 `watch` 每变一次就通知宿主一次。
///
/// 任务结束（发送端随 `Running` 一起 drop）时 `changed()` 返回错误，转发任务随之退出。
/// 通知在独立任务里发出，从不在调用 `start()` 的线程上同步回调——`start()` 往往正持着
/// [`host::IntegrationsState`] 的锁，同步回调再去读状态就是自死锁。
pub(crate) fn spawn_status_forwarder<T: Send + Sync + 'static>(
    mut rx: tokio::sync::watch::Receiver<T>,
    host: &std::sync::Arc<dyn IntegrationHost>,
) {
    let host = std::sync::Arc::clone(host);
    runtime_handle().spawn(async move {
        while rx.changed().await.is_ok() {
            host.status_changed();
        }
    });
}

/// 集成后台任务落在哪个 Tokio 运行时上（A2-01）。
///
/// `start()` 有两类调用方：
///
/// - 设置副作用（`SyncObs` / `SyncTwitch` / `SyncHttpOverlay`）：命令体跑在 Tauri 运行时的
///   阻塞池线程上，线程自带运行时上下文；
/// - 启动第二阶段 `app::boot_runtime`：跑在 `RunEvent::Ready` 回调里，也就是**事件循环主线程**，
///   这条线程**没有** Tokio 上下文。
///
/// 裸 `tokio::spawn` / `TcpListener::from_std` 在后者上直接 panic（`there is no reactor running`），
/// 于是开着任一集成的用户每次启动都在「第一阶段就绪」之后崩掉。
///
/// 口径：当前线程有运行时就用它（生产里就是 Tauri 运行时；单测里是 `#[tokio::test]` 的那个），
/// 否则取 Tauri 的全局运行时（与 `tauri::async_runtime::spawn` 同一个）。需要 reactor 的构造
/// （`TcpListener::from_std`）在 [`tokio::runtime::Handle::enter`] 之内做，任务用
/// [`tokio::runtime::Handle::spawn`] 投递——两者都不要求调用线程自带上下文。
#[must_use]
pub fn runtime_handle() -> tokio::runtime::Handle {
    tokio::runtime::Handle::try_current()
        .unwrap_or_else(|_| tauri::async_runtime::handle().inner().clone())
}

// 三个集成共享的错误类型已提到顶层叶子模块 `crate::integration_error`（WP-2C W3 / P3-4），让 L1 的
// `crate::secrets` 不再经本模块取错误类型。这里留 `pub use`，本目录与外部的 `crate::integrations::IntegrationError`
// / `super::IntegrationError` 照常解析。
pub use crate::integration_error::IntegrationError;

/// 三个集成之一（IR-D-12：同步失败按集成归属到设置副作用的步骤名）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrationKind {
    /// OBS 自动录制（`syncObsClient`）
    Obs,
    /// Twitch 聊天机器人（`syncTwitchBot`）
    Twitch,
    /// OBS 浏览器源 HTTP 覆盖页（`syncHttpOverlay`）
    HttpOverlay,
}

impl IntegrationKind {
    /// 三个集成，按 TS 的同步顺序。
    pub const ALL: [IntegrationKind; 3] = [
        IntegrationKind::Obs,
        IntegrationKind::Twitch,
        IntegrationKind::HttpOverlay,
    ];
}

/// 一次三集成同步的逐项结果（IR-D-12）。
///
/// 旧实现把三个集成的错误拍平成一个列表、再整体当作「当前这一步」的失败：Twitch 配置不完整时
/// 改 OBS 密码，报的却是 `syncObsClient`；一个补丁同时碰到两个集成还会重复记。
#[derive(Debug, Default)]
pub struct IntegrationsSyncReport {
    /// OBS 那一项（含预期态）
    pub obs: Option<IntegrationError>,
    /// Twitch 那一项（含预期态）
    pub twitch: Option<IntegrationError>,
    /// 覆盖页那一项（含预期态）
    pub http_overlay: Option<IntegrationError>,
}

impl IntegrationsSyncReport {
    /// 某个集成的原始错误（含只经 `hs` 字段呈现的预期态）。
    #[must_use]
    pub fn error(&self, kind: IntegrationKind) -> Option<&IntegrationError> {
        match kind {
            IntegrationKind::Obs => self.obs.as_ref(),
            IntegrationKind::Twitch => self.twitch.as_ref(),
            IntegrationKind::HttpOverlay => self.http_overlay.as_ref(),
        }
    }

    /// 某个集成**真正的**失败：剔除预期态（[`IntegrationError::is_expected_state`]）。
    #[must_use]
    pub fn failure(&self, kind: IntegrationKind) -> Option<&IntegrationError> {
        self.error(kind).filter(|e| !e.is_expected_state())
    }

    /// 全部真正的失败，按 OBS / Twitch / 覆盖页的顺序。
    #[must_use]
    pub fn failures(&self) -> Vec<&IntegrationError> {
        IntegrationKind::ALL
            .into_iter()
            .filter_map(|kind| self.failure(kind))
            .collect()
    }
}

/// 三个集成的状态汇总，喂给 `AppState.hs` 的对应字段。
///
/// 字段名与契约 `HsVM`（生成物 `src/shared/contract/state.ts`）逐条对应（见 `hm_core::types` 里
/// `obs_connected` / `obs_foreign_recording` / `obs_auth_error` / `obs_remote_blocked` /
/// `twitch_connected` / `twitch_auth_error` / `http_overlay_ready` / `http_overlay_token_reset`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntegrationsStatus {
    /// OBS 连接与录像状态
    pub obs: obs::ObsStatus,
    /// Twitch 连接与登录失败原文
    pub twitch: twitch::TwitchStatus,
    /// HTTP 覆盖页监听状态
    pub http_overlay: http_overlay::HttpOverlayStatus,
}

impl IntegrationsStatus {
    /// 进帧的那一份（C1-01）：去掉带 token 的覆盖页地址（`url` **不进广播**）。
    #[must_use]
    pub fn frame(&self) -> IntegrationsFrame {
        IntegrationsFrame {
            obs_connected: self.obs.connected,
            obs_foreign_recording: self.obs.foreign_recording,
            obs_auth_failed: self.obs.auth_error.is_some(),
            obs_remote_blocked: self.obs.remote_blocked,
            twitch_connected: self.twitch.connected,
            twitch_auth_error: self.twitch.auth_error.clone(),
            // TS `httpOverlayListenReady(failed, url)`：没失败且已有地址
            http_overlay_ready: self.http_overlay.error.is_none()
                && self.http_overlay.url.is_some(),
            http_overlay_error: self.http_overlay.error.clone(),
            http_overlay_token_reset: self.http_overlay.token_reset,
        }
    }
}

// 进帧快照 `IntegrationsFrame` 的定义搬到 `crate::context`（WP-2C B4：`ShellPlane` 持有它，context 不向上引用
// integrations）；调用方已直引（W3 收尾），这里只是本模块自用的 `use`。按开关套 `whenEnabled` 的 `hs_fields` 仍在下面（同 crate 内给它补的 impl）。
use crate::context::IntegrationsFrame;

/// 三个集成的开关（`obsEnabled` / `twitchEnabled` / `httpOverlayEnabled`）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IntegrationsEnabled {
    pub obs: bool,
    pub twitch: bool,
    pub http_overlay: bool,
}

/// `HsVM` 里 8 个集成字段的取值（已按开关套好 TS 的 `whenEnabled`）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IntegrationsHsFields {
    pub obs_connected: Option<bool>,
    pub obs_foreign_recording: Option<bool>,
    pub obs_auth_error: Option<String>,
    pub obs_remote_blocked: Option<bool>,
    pub twitch_connected: Option<bool>,
    pub twitch_auth_error: Option<String>,
    pub http_overlay_ready: Option<bool>,
    pub http_overlay_error: Option<hm_core::types::HttpOverlayErrorVM>,
    pub http_overlay_token_reset: Option<bool>,
}

impl IntegrationsFrame {
    /// TS `main.ts:607-640` 的逐字段口径：开关关着一律缺省；开着时布尔照实下发（`false` 也下发——
    /// 状态页要据此显示「未连接」/「启动失败」），认证错误只在有时下发。
    #[must_use]
    pub fn hs_fields(&self, enabled: IntegrationsEnabled) -> IntegrationsHsFields {
        let obs = |v: bool| enabled.obs.then_some(v);
        IntegrationsHsFields {
            obs_connected: obs(self.obs_connected),
            obs_foreign_recording: obs(self.obs_foreign_recording),
            obs_auth_error: (enabled.obs && self.obs_auth_failed)
                .then(|| obs::OBS_AUTH_FAILED_I18N.to_string()),
            obs_remote_blocked: obs(self.obs_remote_blocked),
            twitch_connected: enabled.twitch.then_some(self.twitch_connected),
            twitch_auth_error: self.twitch_auth_error.clone().filter(|_| enabled.twitch),
            http_overlay_ready: enabled.http_overlay.then_some(self.http_overlay_ready),
            // 启动失败的原因（开关开着才下发）；没有它而 `ready = false` 即「启动中」
            http_overlay_error: self
                .http_overlay_error
                .clone()
                .filter(|_| enabled.http_overlay),
            // TS `whenEnabled(httpOverlayEnabled && httpOverlayTokenReset, true)`
            http_overlay_token_reset: (enabled.http_overlay && self.http_overlay_token_reset)
                .then_some(true),
        }
    }
}

/// 三个集成的持有者。`AppContext` 持一份。
///
/// 只是个便利聚合：三个集成各自独立，互不通信。
#[derive(Debug, Default)]
pub struct Integrations {
    /// OBS 自动录制
    pub obs: obs::ObsIntegration,
    /// Twitch 聊天机器人
    pub twitch: twitch::TwitchIntegration,
    /// OBS 浏览器源 HTTP 覆盖页
    pub http_overlay: http_overlay::HttpOverlayIntegration,
}

impl Integrations {
    /// 按当前设置重新拉起三个集成（设置变更时调用；等价 TS 的
    /// `syncObsClient()` + `syncTwitchBot()` + `syncHttpOverlay()`）。
    ///
    /// 每个集成自己判断「没开就停」；单个集成失败不影响另外两个。结果**逐集成**返回
    /// （IR-D-12），预期态与真正的失败由 [`IntegrationsSyncReport::failure`] 区分。
    pub fn sync(
        &mut self,
        settings: &hm_core::types::AppSettings,
        host: &std::sync::Arc<dyn IntegrationHost>,
        token: &str,
    ) -> IntegrationsSyncReport {
        // 结构体字面量按书写顺序求值：OBS → Twitch → 覆盖页，与 TS 同序
        IntegrationsSyncReport {
            obs: self
                .obs
                .start(&obs::ObsConfig::from_settings(settings), host)
                .err(),
            twitch: self
                .twitch
                .start(&twitch::TwitchConfig::from_settings(settings), host)
                .err(),
            http_overlay: self
                .http_overlay
                .start(
                    &http_overlay::HttpOverlayConfig::from_settings(settings, token),
                    host,
                )
                .err(),
        }
    }

    /// 三个集成的当前状态。
    #[must_use]
    pub fn status(&self) -> IntegrationsStatus {
        IntegrationsStatus {
            obs: self.obs.status(),
            twitch: self.twitch.status(),
            http_overlay: self.http_overlay.status(),
        }
    }

    /// 全部停机（退出前调用）。
    pub fn stop_all(&mut self) {
        self.obs.stop();
        self.twitch.stop();
        self.http_overlay.stop();
    }
}

#[cfg(test)]
pub(crate) mod test_host {
    //! 单测共用的 [`IntegrationHost`] 桩：固定卡组 / 固定战绩 / 可切换的 `in_game`。

    use std::sync::atomic::{AtomicBool, Ordering};

    use hm_core::types::{CardVM, DeckSource, DeckVM, SideboardGroupVM};

    use super::{IntegrationHost, WinrateSummary};

    /// 固定返回一份两张牌 + 一组备牌的卡组。
    #[derive(Debug, Default)]
    pub struct StubHost {
        /// `deck_vm()` 是否给卡组
        pub has_deck: bool,
        /// `in_game()` 的返回值（可在测试中切换）
        pub in_game: AtomicBool,
        /// `game_has_result()` 的返回值
        pub has_result: AtomicBool,
        /// `winrate_summary()` 的返回值
        pub record: WinrateSummary,
    }

    impl StubHost {
        /// 带卡组的桩。
        #[must_use]
        pub fn with_deck() -> Self {
            Self {
                has_deck: true,
                record: WinrateSummary {
                    w: 3,
                    l: 1,
                    games: 4,
                    ..WinrateSummary::default()
                },
                ..Self::default()
            }
        }
    }

    /// 与 `httpOverlay.test.ts:118` 的夹具同形：火球术 ×2（4 费）、冰枪术 ×1（1 费），
    /// 备牌区一组（乐队经理精英牛头人酋长 → 乐队成员甲 / 乙）。
    #[must_use]
    pub fn fixture_deck() -> DeckVM {
        let card = |name: &str, cost: i64, remaining: i64| CardVM {
            card_id: name.to_owned(),
            name: name.to_owned(),
            cost,
            initial: remaining,
            remaining,
            ..CardVM::default()
        };
        DeckVM {
            name: "测试卡组".to_owned(),
            source: DeckSource::Manual,
            code: Some("AAECAQcGkAI=".to_owned()),
            total_remaining: 28,
            cards: vec![card("火球术", 4, 2), card("冰枪术", 1, 1)],
            sideboards: vec![SideboardGroupVM {
                owner_card_id: "ETC_080".to_owned(),
                owner_name: "乐队经理精英牛头人酋长".to_owned(),
                cards: vec![card("乐队成员甲", 2, 1), card("乐队成员乙", 3, 1)],
            }],
            ..DeckVM::default()
        }
    }

    impl IntegrationHost for StubHost {
        fn deck_vm(&self) -> Option<DeckVM> {
            self.has_deck.then(fixture_deck)
        }

        fn winrate_summary(&self) -> WinrateSummary {
            self.record
        }

        fn in_game(&self) -> bool {
            self.in_game.load(Ordering::Relaxed)
        }

        fn game_has_result(&self) -> bool {
            self.has_result.load(Ordering::Relaxed)
        }

        fn hs_process_running(&self) -> bool {
            true
        }

        fn awaiting_fresh_game_state(&self) -> bool {
            false
        }

        fn text(&self, _key: &str, fallback: &str) -> String {
            fallback.to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{test_host::StubHost, IntegrationHost, WinrateSummary};

    #[test]
    fn host_defaults_match_ts_fallbacks() {
        let host = StubHost::default();
        // 默认实现：没有结果、炉石在跑、不等新状态、i18n 回退 fallback
        assert!(!host.game_has_result());
        assert!(host.hs_process_running());
        assert!(!host.awaiting_fresh_game_state());
        assert_eq!(
            host.text("twitch.reply.noDeck", "No deck right now"),
            "No deck right now"
        );
        assert_eq!(host.winrate_summary(), WinrateSummary::default());
        assert!(host.deck_vm().is_none());
    }

    /// 全部关掉时 `sync()` 不报错、状态全是默认值、`stop_all()` 可重复调用。
    #[tokio::test]
    async fn sync_with_everything_disabled_is_a_no_op() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let settings = hm_core::types::AppSettings::default();
        let mut integrations = super::Integrations::default();
        let report = integrations.sync(&settings, &host, "0123456789abcdef0123456789abcdef");
        assert!(
            report.obs.is_none() && report.twitch.is_none() && report.http_overlay.is_none(),
            "三个开关都是关的，不该有错：{report:?}"
        );
        assert_eq!(integrations.status(), super::IntegrationsStatus::default());
        integrations.stop_all();
        integrations.stop_all();
        assert_eq!(integrations.status(), super::IntegrationsStatus::default());
    }

    /// 打开覆盖页（端口 0）后 `status()` 能汇总出就绪状态，另外两个仍是默认值。
    #[tokio::test]
    async fn sync_reports_per_integration_status() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
        let mut integrations = super::Integrations::default();
        // `AppSettings.httpOverlayPort = 0` 会被 http_overlay_listen_port 回退成 9666，
        // 与并行跑的其它测试抢固定端口；这里绕开 from_settings，直接让内核选端口。
        integrations
            .http_overlay
            .start(
                &super::http_overlay::HttpOverlayConfig {
                    enabled: true,
                    port: 0,
                    lang: hm_core::types::Lang::ZhCn,
                    token: "0123456789abcdef0123456789abcdef".to_owned(),
                },
                &host,
            )
            .expect("监听");
        let st = integrations.status();
        assert!(st.http_overlay.ready);
        assert!(st.http_overlay.bound_port.is_some_and(|p| p != 0));
        assert_eq!(st.obs, super::obs::ObsStatus::default());
        assert_eq!(st.twitch, super::twitch::TwitchStatus::default());
        integrations.stop_all();
    }

    fn other_error() -> hm_core::types::HttpOverlayErrorVM {
        hm_core::types::HttpOverlayErrorVM {
            kind: hm_core::types::HttpOverlayErrorKind::Other,
            port: None,
            detail: "拒绝访问".to_owned(),
        }
    }

    /// C1-01：进帧的那一份不带地址（带 token），覆盖页「就绪」= 没失败且有地址（TS
    /// `httpOverlayListenReady`）；OBS 认证错误折成一位。
    #[test]
    fn status_frame_drops_the_url_and_derives_ready() {
        let mut st = super::IntegrationsStatus::default();
        st.http_overlay.url = Some("http://127.0.0.1:9666/deck?token=secret".to_owned());
        st.http_overlay.token_reset = true;
        st.obs.auth_error = Some(super::obs::ObsAuthError::AuthFailed);
        st.twitch.auth_error = Some("Login authentication failed".to_owned());
        let frame = st.frame();
        assert!(frame.http_overlay_ready);
        assert!(frame.http_overlay_token_reset);
        assert!(frame.obs_auth_failed);
        assert_eq!(
            frame.twitch_auth_error.as_deref(),
            Some("Login authentication failed")
        );
        assert!(
            !format!("{frame:?}").contains("secret"),
            "带 token 的地址不得进帧"
        );
        assert_eq!(frame.http_overlay_error, None);
        st.http_overlay.error = Some(other_error());
        let failed = st.frame();
        assert!(!failed.http_overlay_ready, "监听失败不算就绪");
        assert_eq!(failed.http_overlay_error, Some(other_error()));
        st.http_overlay.error = None;
        st.http_overlay.url = None;
        let starting = st.frame();
        assert!(!starting.http_overlay_ready, "还没有地址不算就绪");
        assert_eq!(starting.http_overlay_error, None, "启动中不是失败");
    }

    /// `hs.httpOverlayError` 只在开关开着且启动失败时下发，原样照搬；启动中（未就绪、无错误）不下发。
    #[test]
    fn http_overlay_error_follows_the_switch() {
        let on = super::IntegrationsEnabled {
            http_overlay: true,
            ..super::IntegrationsEnabled::default()
        };
        let failed = super::IntegrationsFrame {
            http_overlay_error: Some(other_error()),
            ..super::IntegrationsFrame::default()
        };
        let hs = failed.hs_fields(on);
        assert_eq!(hs.http_overlay_ready, Some(false));
        assert_eq!(hs.http_overlay_error, Some(other_error()));
        let off = failed.hs_fields(super::IntegrationsEnabled::default());
        assert_eq!(
            (off.http_overlay_ready, off.http_overlay_error),
            (None, None)
        );
        let starting = super::IntegrationsFrame::default().hs_fields(on);
        assert_eq!(
            (starting.http_overlay_ready, starting.http_overlay_error),
            (Some(false), None)
        );
    }

    /// 数 `status_changed` 调用次数的宿主桩。
    #[derive(Debug, Default)]
    struct CountingHost {
        changed: std::sync::atomic::AtomicUsize,
    }

    impl IntegrationHost for CountingHost {
        fn deck_vm(&self) -> Option<hm_core::types::DeckVM> {
            None
        }
        fn winrate_summary(&self) -> WinrateSummary {
            WinrateSummary::default()
        }
        fn in_game(&self) -> bool {
            false
        }
        fn game_has_result(&self) -> bool {
            false
        }
        fn hs_process_running(&self) -> bool {
            true
        }
        fn awaiting_fresh_game_state(&self) -> bool {
            false
        }
        fn text(&self, _key: &str, fallback: &str) -> String {
            fallback.to_owned()
        }
        fn status_changed(&self) {
            self.changed
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// C1-01：集成状态的变化要通知宿主（宿主据此发布进帧并广播）。旧实现里状态只躺在
    /// `watch` 里，生产从不读取——OBS 连上 / 断开、token 重生成，界面都看不见。
    #[tokio::test]
    async fn status_changes_are_forwarded_to_the_host() {
        let counting = Arc::new(CountingHost::default());
        let host: Arc<dyn IntegrationHost> = counting.clone();
        let mut integrations = super::Integrations::default();
        integrations
            .http_overlay
            .start(
                &super::http_overlay::HttpOverlayConfig {
                    enabled: true,
                    port: 0,
                    lang: hm_core::types::Lang::ZhCn,
                    token: "0123456789abcdef0123456789abcdef".to_owned(),
                },
                &host,
            )
            .expect("监听");
        integrations.http_overlay.set_token_reset(true);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while counting.changed.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            assert!(
                std::time::Instant::now() < deadline,
                "token 重生成提示变化没有通知宿主"
            );
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        integrations.stop_all();
    }

    /// A2-01：启动第二阶段（`app::boot_runtime`，跑在 `RunEvent::Ready` 的事件循环主线程上）
    /// **没有** Tokio 上下文。三个集成都开着时，在这样一条线程上 `sync` 不许 panic
    /// （旧实现裸 `tokio::spawn` / `TcpListener::from_std` → `there is no reactor running`，
    /// 开着任一集成的用户每次启动即崩），而且起来的服务要真的在运行时上跑：
    /// 覆盖页能在绑定的端口上回 200。
    #[test]
    fn sync_on_a_thread_without_tokio_context_starts_every_integration() {
        const TOKEN: &str = "0123456789abcdef0123456789abcdef";
        // 先让内核挑一个空闲端口再交给覆盖页（`from_settings` 把 0 回退成固定的 9666，
        // 会与本机 / 并行测试抢端口）
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .expect("取空闲端口");
        let joined = std::thread::spawn(move || {
            assert!(
                tokio::runtime::Handle::try_current().is_err(),
                "前提：本线程没有 Tokio 上下文（与 Tauri 事件循环主线程相同）"
            );
            let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
            let settings = hm_core::types::AppSettings {
                // 端口 1 上不会有 obs-websocket：任务起得来、连接立刻失败进退避
                obs_enabled: true,
                obs_url: "ws://127.0.0.1:1".to_owned(),
                twitch_enabled: true,
                twitch_channel: "mychannel".to_owned(),
                twitch_oauth: "oauth:abc123token".to_owned(),
                twitch_nick: "mynick".to_owned(),
                http_overlay_enabled: true,
                http_overlay_port: i64::from(port),
                ..hm_core::types::AppSettings::default()
            };
            let mut integrations = super::Integrations::default();
            let report = integrations.sync(&settings, &host, TOKEN);
            let errs = super::IntegrationKind::ALL
                .into_iter()
                .filter(|kind| report.error(*kind).is_some())
                .count();
            let status = integrations.status();
            // 服务确实在跑：同步 socket 发一个带 token 的请求
            let reply = (|| -> std::io::Result<String> {
                use std::io::{Read as _, Write as _};
                let mut sock = std::net::TcpStream::connect(("127.0.0.1", port))?;
                sock.set_read_timeout(Some(std::time::Duration::from_secs(10)))?;
                write!(
                    sock,
                    "GET /deck.json HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\
                     x-overlay-token: {TOKEN}\r\nConnection: close\r\n\r\n"
                )?;
                let mut out = String::new();
                sock.read_to_string(&mut out)?;
                Ok(out)
            })();
            integrations.stop_all();
            (errs, status, reply)
        })
        .join();
        let (errs, status, reply) =
            joined.expect("无 Tokio 上下文的线程上 sync 不许 panic（A2-01）");
        assert_eq!(errs, 0, "三个集成的配置都合法");
        assert!(status.http_overlay.ready, "覆盖页已监听");
        assert_eq!(status.http_overlay.bound_port, Some(port));
        let reply = reply.expect("覆盖页可连");
        assert!(
            reply.starts_with("HTTP/1.1 200"),
            "服务任务要真的跑在运行时上：{reply}"
        );
    }

    /// IR-D-12：三个集成的同步结果逐项归属。Twitch 开着但频道还没填、OBS 地址非本机未 opt-in、
    /// 端口被占——这些「预期态」经 `hs` 字段呈现，不算副作用失败；真正的失败（地址解析不出）
    /// 只记在自己那一项上，不串到别的集成。
    #[tokio::test]
    async fn sync_report_attributes_errors_per_integration_and_skips_expected_states() {
        use super::{IntegrationError, IntegrationKind};
        const TOKEN: &str = "0123456789abcdef0123456789abcdef";
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let base = hm_core::types::AppSettings {
            // 端口 1 上不会有 obs-websocket：任务起得来、连接失败进退避
            obs_enabled: true,
            obs_url: "ws://127.0.0.1:1".to_owned(),
            // 刚打开 Twitch、还没填频道
            twitch_enabled: true,
            twitch_channel: String::new(),
            ..hm_core::types::AppSettings::default()
        };
        let mut integrations = super::Integrations::default();

        let report = integrations.sync(&base, &host, TOKEN);
        assert!(
            matches!(report.twitch, Some(IntegrationError::TwitchBadConfig)),
            "{report:?}"
        );
        assert!(
            report.failure(IntegrationKind::Twitch).is_none(),
            "配置不完整是预期态"
        );
        assert!(report.error(IntegrationKind::Obs).is_none());
        assert!(report.failures().is_empty(), "{report:?}");

        // 远程被拒：同样是预期态（hs.obsRemoteBlocked）
        let remote = hm_core::types::AppSettings {
            obs_url: "ws://192.168.1.4:4455".to_owned(),
            ..base.clone()
        };
        let report = integrations.sync(&remote, &host, TOKEN);
        assert!(matches!(
            report.obs,
            Some(IntegrationError::ObsRemoteBlocked(_))
        ));
        assert!(report.failure(IntegrationKind::Obs).is_none());
        assert!(report.failures().is_empty(), "{report:?}");

        // 真正的失败（地址解析不出 ws/wss 端点 → ObsBadUrl）只归 OBS。`wss://` 已支持（IR-D-14），
        // 解析失败只剩非 ws/wss 的 scheme：要先 opt-in 远程，才越得过本机判定走到解析这一步
        let bad = hm_core::types::AppSettings {
            obs_url: "http://127.0.0.1:4455".to_owned(),
            obs_allow_remote: true,
            ..base.clone()
        };
        let report = integrations.sync(&bad, &host, TOKEN);
        assert!(matches!(
            report.failure(IntegrationKind::Obs),
            Some(IntegrationError::ObsBadUrl(_))
        ));
        assert!(report.failure(IntegrationKind::Twitch).is_none());
        assert!(report.failure(IntegrationKind::HttpOverlay).is_none());
        assert_eq!(report.failures().len(), 1);

        // 端口被占：预期态（hs.httpOverlayReady = false）
        let busy = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("占端口");
        let port = busy.local_addr().expect("端口").port();
        let overlay = hm_core::types::AppSettings {
            http_overlay_enabled: true,
            http_overlay_port: i64::from(port),
            ..base.clone()
        };
        let report = integrations.sync(&overlay, &host, TOKEN);
        assert!(matches!(
            report.http_overlay,
            Some(IntegrationError::HttpOverlayListen { .. })
        ));
        assert!(report.failure(IntegrationKind::HttpOverlay).is_none());
        let error = integrations
            .status()
            .http_overlay
            .error
            .expect("记下失败原因");
        assert_eq!(
            (error.kind, error.port),
            (hm_core::types::HttpOverlayErrorKind::PortInUse, Some(port)),
            "经 hs 字段呈现：{error:?}"
        );
        integrations.stop_all();
    }

    /// A10 白名单：K2 crate 级 lint：扫整个 hm-app `src/`，要求 Tokio 上下文的调用只许落在异步上下文 / 白名单函数里（同步路径上即 panic，A2-01）。
    ///
    /// A2-01 源码守卫（IR-D-16 补齐）：要求调用线程自带 Tokio 上下文的写法分两类。
    ///
    /// 1. 裸 `tokio::spawn` / `tokio::task::spawn` / `Handle::current()` / `TcpListener::from_std`：
    ///    只许出现在白名单函数里，且该函数要么是**异步函数**（已经跑在运行时上），要么在调用之前
    ///    显式 `.enter()` 了运行时；
    /// 2. `tokio::time::{sleep, sleep_until, interval, interval_at, timeout, timeout_at}` 与
    ///    `tokio::task::spawn_blocking`：构造时同样要取当前运行时（没有就 panic），只许出现在异步
    ///    上下文里——`async fn` 的函数体，或同步函数里一个尚未闭合的 `async { … }` /
    ///    `async move { … }` 块（交给 `tauri::async_runtime::spawn` 之类跑在运行时上）；同步路径上
    ///    只有显式 `.enter()` 之后才行。旧守卫只查第 1 类，同步 fn 里写一个 `tokio::time::timeout`
    ///    门禁照样全绿，开着集成的用户每次启动都崩（A2-01 复发）。
    ///
    /// 其余同步路径（可能在事件循环主线程上被调）一律经 [`super::runtime_handle`] 或
    /// `tauri::async_runtime::{spawn, spawn_blocking}`。只豁免本守卫所在的 `tests` 模块（它自己的
    /// 字面量）；`mod.rs` 的非测试代码照查（旧守卫整个文件跳过）。
    #[test]
    fn runtime_bound_calls_only_in_allowlisted_async_bodies() {
        const ALLOW: &[(&str, &str)] = &[
            // async fn：每连接一条任务
            ("integrations/http_overlay.rs", "serve"),
            // 同步 fn：`from_std` 包在 `runtime_handle().enter()` 里
            ("integrations/http_overlay.rs", "start"),
        ];
        const NEEDLES: &[&str] = &[
            "tokio::spawn(",
            "tokio::task::spawn(",
            "Handle::current()",
            "TcpListener::from_std(",
        ];
        /// 只要求异步上下文、不要求白名单的写法（IR-D-16）。按 `time::` / `task::` 匹配，
        /// `use tokio::time;` 之后的 `time::sleep(` 也照得出。
        const ASYNC_ONLY_NEEDLES: &[&str] = &[
            "time::sleep(",
            "time::sleep_until(",
            "time::interval(",
            "time::interval_at(",
            "time::timeout(",
            "time::timeout_at(",
            "task::spawn_blocking(",
        ];
        /// 本守卫所在的 `tests` 模块的起点：`mod.rs` 只扫它之前的部分。
        const OWN_TESTS: &str = "\n#[cfg(test)]\nmod tests {";

        /// 调用点是否落在一个尚未闭合的 `async { … }` / `async move { … }` 块里
        /// （按花括号配对；`seg` 是所在函数从 `fn ` 到调用点的源码）。
        fn inside_async_block(seg: &str) -> bool {
            ["async move {", "async {"].iter().any(|pat| {
                seg.match_indices(pat).any(|(i, _)| {
                    let mut depth = 1_i32;
                    for ch in seg[i + pat.len()..].chars() {
                        match ch {
                            '{' => depth += 1,
                            '}' => depth -= 1,
                            _ => {}
                        }
                        if depth == 0 {
                            return false;
                        }
                    }
                    true
                })
            })
        }

        /// 一份源码里的违例（`rel` 是相对 `src/` 的路径）。
        fn offenders_in(rel: &str, text: &str) -> Vec<String> {
            let mut out = Vec::new();
            let needles = NEEDLES
                .iter()
                .map(|n| (*n, true))
                .chain(ASYNC_ONLY_NEEDLES.iter().map(|n| (*n, false)));
            for (needle, strict) in needles {
                for (at, _) in text.match_indices(needle) {
                    let line_start = text[..at].rfind('\n').map_or(0, |i| i + 1);
                    let line = text[line_start..at].trim_start();
                    if line.starts_with("//") {
                        continue; // 注释
                    }
                    // 所在函数：往回找最近的 `fn <名字>`
                    let before = &text[..at];
                    let fn_at = before.rfind("fn ").unwrap_or(0);
                    let name: String = before[(fn_at + 3).min(before.len())..]
                        .chars()
                        .take_while(|c| c.is_alphanumeric() || *c == '_')
                        .collect();
                    let is_async = before[..fn_at].trim_end().ends_with("async");
                    let entered = before[fn_at..].contains(".enter()");
                    let allowed = if strict {
                        (is_async || entered) && ALLOW.contains(&(rel, name.as_str()))
                    } else {
                        is_async || entered || inside_async_block(&before[fn_at..])
                    };
                    if !allowed {
                        out.push(format!("{rel}: fn {name} → {needle}"));
                    }
                }
            }
            out
        }

        // 守卫自检（IR-D-16 的复现）：同步 fn 里的 `tokio::time::sleep` 必须照出来；
        // 交给运行时的 async 块里、async fn 里的不算
        assert_eq!(
            offenders_in(
                "x.rs",
                "pub fn start() {\n    let _ = tokio::time::sleep(d);\n}\n"
            ),
            vec!["x.rs: fn start → time::sleep(".to_string()]
        );
        assert_eq!(
            offenders_in(
                "x.rs",
                "fn start() {\n    let t = tokio::time::timeout(d, f);\n}\n"
            )
            .len(),
            1
        );
        assert_eq!(
            offenders_in(
                "x.rs",
                "fn start() {\n    let _ = tokio::task::spawn_blocking(f);\n}\n"
            )
            .len(),
            1
        );
        assert!(offenders_in(
            "x.rs",
            "fn start() {\n    rt.spawn(async move {\n        tokio::time::sleep(d).await;\n    });\n}\n"
        )
        .is_empty());
        assert!(offenders_in(
            "x.rs",
            "async fn run() {\n    tokio::time::sleep(d).await;\n}\n"
        )
        .is_empty());
        assert_eq!(
            offenders_in(
                "x.rs",
                "fn start() {\n    rt.spawn(async move {\n        work().await;\n    });\n    let _ = tokio::time::interval(d);\n}\n"
            )
            .len(),
            1,
            "async 块已经闭合，之后的调用又回到同步路径"
        );

        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("读源码目录").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    out.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&root, &mut files);
        let mut offenders = Vec::new();
        for file in files {
            let rel = file
                .strip_prefix(&root)
                .expect("相对路径")
                .to_string_lossy()
                .replace('\\', "/");
            let full = std::fs::read_to_string(&file)
                .expect("读源码")
                .replace("\r\n", "\n");
            let text = if rel == "integrations/mod.rs" {
                assert!(full.contains(OWN_TESTS), "找不到守卫所在的 tests 模块");
                full.split(OWN_TESTS).next().unwrap_or_default().to_string()
            } else {
                full
            };
            offenders.extend(offenders_in(&rel, &text));
        }
        assert!(
            offenders.is_empty(),
            "要求 Tokio 上下文的调用出现在同步路径上（A2-01：事件循环主线程没有运行时）：{offenders:#?}"
        );
    }

    #[test]
    fn host_is_object_safe_and_shareable() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
        let cloned = Arc::clone(&host);
        assert_eq!(
            cloned.winrate_summary(),
            WinrateSummary {
                w: 3,
                l: 1,
                games: 4,
                ..WinrateSummary::default()
            }
        );
        assert_eq!(
            cloned.deck_vm().map(|d| d.name),
            Some("测试卡组".to_owned())
        );
    }
}
