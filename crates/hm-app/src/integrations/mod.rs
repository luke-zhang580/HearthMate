//! # 外部集成：OBS 录像 / Twitch 聊天机器人 / OBS 浏览器源 HTTP 覆盖页 / 主播模式脱敏 / 密钥存储
//!
//! 对应 TS 的 `src/main/{obs,twitchBot,httpOverlay,mainIntegrations,streamerMode}.ts`
//! 与 `src/shared/streamer.ts`（规格 `docs/rust/00-架构与阶段.md` §3 倒数第四行）。
//!
//! ## 1. TS → Rust 对应表
//!
//! | TS 符号（文件:导出） | Rust 对应 | 备注 |
//! | --- | --- | --- |
//! | `obs.ts:obsAuthString` | [`obs::obs_auth_string`] | 官方向量见 `obs` 的单测；生产路径由 `obws` 内部做同一计算 |
//! | `obs.ts:obsCloseIsFatalAuth` / `OBS_CLOSE_*` | [`obs::obs_close_is_fatal_auth`] | 4007 / 4008 / 4009 熔断 |
//! | `obs.ts:applyReconnectJitter` | [`obs::apply_reconnect_jitter`] | ±15% |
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
//! | `twitchBot.ts:twitchNextReconnectDelay` | [`twitch::twitch_next_reconnect_delay`] | 10 s → 5 min + 抖动 |
//! | `twitchBot.ts:twitchDeckShare` | [`twitch::twitch_deck_share`] | 只透出卡组名 + 卡组码 |
//! | `twitchBot.ts:TwitchBot` | [`twitch::TwitchIntegration`] | 手写最小 IRC，见 §3 |
//! | `httpOverlay.ts:isAllowedHostHeader` | [`http_overlay::is_allowed_host_header`] | 防 DNS rebinding |
//! | `httpOverlay.ts:httpOverlayListenPort` | [`http_overlay::http_overlay_listen_port`] | 非法 / 越界回退 9666 |
//! | `httpOverlay.ts:buildDeckHtml` / `escapeHtml` | [`http_overlay::build_deck_html`] / [`http_overlay::escape_html`] | HTML/CSS/JS 模板整段搬 |
//! | `httpOverlay.ts:deckToOverlayJson` | [`http_overlay::OverlayDeckJson::from_deck_vm`] | |
//! | `httpOverlay.ts:HttpOverlayServer` | [`http_overlay::HttpOverlayIntegration`] | `axum` |
//! | `httpOverlay.ts:maskedHttpOverlayUrl`（转出自 `shared/settingsMeta`） | [`http_overlay::masked_http_overlay_url`] | 设置页展示口径 |
//! | `mainIntegrations.ts:encryptSecretForDisk` / `decryptSecretFromDisk` | [`secrets`] 整模块 | `safeStorage` → `keyring`，见 §4 |
//! | `streamerMode.ts` + `shared/streamer.ts` | [`streamer`] 整模块 | 纯函数 |
//!
//! 未搬（属于别的包）：`mainIntegrations.ts` 里的 `MemoryReaderService` 编排（→ `hm-memory` /
//! W1-shell）、`applyNetworkFetch` / `applyProxySettings`（→ `hm-data::net`）、
//! `applyPendingSidecarEnrichment` / `applyMemoryArenaDeckFromReader`（→ W1-shell）。
//!
//! ## 2. 砍掉的 OBS 状态位清单
//!
//! 审阅结论：`src/main/obs.ts` 的 `ObsClient` 为了「端点迁移期间不丢录像所有权」堆了
//! 一套跨连接的多版本状态机，实际只服务三条用户可见语义。本移植**只保留**：
//!
//! 1. **开局开录**（`inGame` 上沿 → `StartRecord`）；
//! 2. **终局停录**（`inGame` 下沿 → `StopRecord`；有结果时延后 [`obs::OBS_STOP_DELAY_MS`]）；
//! 3. **我们开的才停**（`owned` 为真才发 `StopRecord`；他人录像只置提示位不打断）。
//!
//! 逐条砍掉的 TS 字段 / 机制（`src/main/obs.ts` 行号为 d4448bb 时的位置）：
//!
//! | TS 字段 / 机制 | 行 | 砍掉的理由 |
//! | --- | --- | --- |
//! | `recordingIntentGeneration` | 193 | 只用来让端点迁移不覆盖更新的意图；迁移已砍，意图退化为单一 `desired` 布尔 |
//! | `recordingIntentBlocked` | 195 | 退出收尾期拒新 `StartRecord`；改为 `stop()` 直接结束任务，任务结束后没有消费者 |
//! | `recordingStarting` | 199 | `StartRecord` 响应可能随断线丢失时的「半所有权」；`obws` 的请求在断线时直接 `Err`，改为断线即放弃所有权并在重连后按实况收敛 |
//! | `recordingStartingStopAttempts` | 201 | 上条的有界收敛计数，随之消失 |
//! | `recordingEndpoint` | 202 | 所有权绑端点；连接换端点时任务整个重启，所有权天然随之失效 |
//! | `endpointMigration` + `deferConfiguration` + `deferredConfigureTimer` | 204 / 340 / 211 | 「把本应用的录像从旧端点迁到新端点」；改设置即重启任务，不做迁移 |
//! | `configureChain` + `configureGeneration` | 209 / 210 | 串行化 configure 的链式 Promise；Rust 侧 configure 是发一条命令给单个任务，天然串行 |
//! | `reconcilePromise` / `reconcileRequested` / `scheduleRecordingReconcile` | 206 / 207 / 208 | 重入保护与失败重试；对账改为任务主循环里固定节拍（[`obs::OBS_RECONCILE_TICK`]）的一次 `GetRecordStatus`，无重入可能 |
//! | `settleAndDisconnect` / `orderedStop` | 454 / 467 | 退出前抢在 `StartRecord` 之后插入有序 `StopRecord`；改为 `stop()` 里一次 best-effort `StopRecord` + 超时 |
//! | `obsShouldHoldQuit` / `obsHoldQuitShouldBlock` | 165 / 160 | 退出流程的 `preventDefault`，属于窗口/生命周期，归 W1-shell |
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
//! - **唯一的复活路径是用户改设置**：`start()` 收到与当前不同的 `channel`/`oauth`/`nick`
//!   即清空 `auth_failed` 与 `auth_error` 并重新连接（TS `sync()` 同语义）。
//! - 本应用**不做令牌刷新**：TS 版没有 refresh token，也没有 client secret；
//!   `twitch-irc` crate 的 `refreshing-token-*` 特性要求应用注册 client id/secret，
//!   属于产品决策而非移植，不在本包范围。
//! - 令牌只在内存与密钥库（[`secrets`]）里是明文，出站只出现在 `PASS` 行；日志与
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
//! 三个集成都是 `start(settings, host) / stop() / status()` 三件套，由 W1-shell 的
//! `AppContext` 持有并在设置变更时重新 `start`。真值经 [`IntegrationHost`] 注入：
//! 本波次给的是 trait 与桩实现，W2 换成 hm-core 的 tracker / hm-data 的战绩库。

#![deny(unsafe_code)]

use hm_core::types::DeckVM;

pub mod host;
pub mod http_overlay;
pub mod obs;
pub mod secrets;
pub mod streamer;
pub mod twitch;

/// 今日战绩（`src/main/matchRecord.ts:todayRecordFrom` 的返回形状 `{ w, l }`）。
///
/// Twitch 的 `!wr` 用它作 `{w}` / `{l}` 的替换值。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WinrateSummary {
    /// 今日胜场
    pub w: i64,
    /// 今日负场
    pub l: i64,
}

/// 集成读取应用状态的唯一入口。
///
/// TS 侧这些值是 `mainIntegrations.ts` 里对 `AppContext` 的直接字段访问
/// （`ctx.tracker?.deckVM()` / `todayRecordFrom(ctx.matches.list())` /
/// `gameIsInProgress(ctx.tracker?.gameVM())`）。Rust 侧收敛成一个 trait：
///
/// - 本包不依赖 hm-core 的 tracker（W1-tracker 还没落地），也不依赖 hm-data 的战绩库；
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
/// 带默认实现的四条是为了让桩实现与单测只写前三条；W2 必须逐条接真值，
/// 否则 `hsProcessRunning` 恒真会让「炉石没开也录像」回归。
pub trait IntegrationHost: std::fmt::Debug + Send + Sync + 'static {
    /// 当前我方卡组面板；无对局 / 无卡组时 `None`。
    fn deck_vm(&self) -> Option<DeckVM>;

    /// 今日战绩（本地日历日）。
    fn winrate_summary(&self) -> WinrateSummary;

    /// 追踪器认为正处于对局中。
    fn in_game(&self) -> bool;

    /// 本局已有结果（胜 / 负 / 平）。
    fn game_has_result(&self) -> bool {
        false
    }

    /// 炉石进程在跑（`hsPath.ts:hsProcessAllowsAction` 的输入之一）。
    fn hs_process_running(&self) -> bool {
        true
    }

    /// 正在等一帧全新的对局状态（重连 / 冷启动后的闩）。
    fn awaiting_fresh_game_state(&self) -> bool {
        false
    }

    /// i18n 取串；缺 key 时回退 `fallback`（TS `ctx.i18n.t(key, fallback)`）。
    fn text(&self, _key: &str, fallback: &str) -> String {
        fallback.to_owned()
    }
}

/// 三个集成共享的错误类型。
///
/// 运行期一律 `Result`，不 `unwrap`（规格 §2.4）。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IntegrationError {
    /// OBS 地址不是本机且未 opt-in `obsAllowRemote`（A-18）。
    #[error("OBS 地址非本机且未开启 obsAllowRemote：{0}")]
    ObsRemoteBlocked(String),
    /// OBS 地址不是合法的 `ws://host:port`。
    #[error("OBS 地址无法解析为 ws/wss 端点：{0}")]
    ObsBadUrl(String),
    /// Twitch 频道 / 昵称 / 令牌没通过白名单。
    #[error(
        "Twitch 配置未通过白名单校验（channel/nick 需 ^[a-z0-9_]{{1,25}}$，oauth 需字母数字）"
    )]
    TwitchBadConfig,
    /// rustls 客户端配置构建失败（协议版本集合非法等）。
    #[error("Twitch TLS 配置失败：{0}")]
    TwitchTls(String),
    /// 监听 127.0.0.1:port 失败（端口被占用等）。
    #[error("HTTP 覆盖页监听 127.0.0.1:{port} 失败：{source}")]
    HttpOverlayListen {
        /// 监听端口
        port: u16,
        /// 底层 IO 错误
        #[source]
        source: std::io::Error,
    },
    /// 密钥库读写失败。
    #[error("密钥库操作失败（{op}）：{detail}")]
    Secret {
        /// 操作名（get / set / delete）
        op: &'static str,
        /// 后端给的原因
        detail: String,
    },
    /// 集成尚未 `start()`。
    #[error("集成未启动")]
    NotStarted,
}

/// 三个集成的状态汇总，喂给 `AppState.hs` 的对应字段。
///
/// 字段名与 `src/shared/types.ts` 的 `HsVM` 逐条对应（见 `hm_core::types` 里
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

/// 三个集成的持有者。W1-shell 的 `AppContext` 持一份。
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
    /// 每个集成自己判断「没开就停」；单个集成失败不影响另外两个，失败原因按序返回。
    pub fn sync(
        &mut self,
        settings: &hm_core::types::AppSettings,
        host: &std::sync::Arc<dyn IntegrationHost>,
        token: &str,
    ) -> Vec<IntegrationError> {
        let mut errs = Vec::new();
        if let Err(e) = self
            .obs
            .start(&obs::ObsConfig::from_settings(settings), host)
        {
            errs.push(e);
        }
        if let Err(e) = self
            .twitch
            .start(&twitch::TwitchConfig::from_settings(settings), host)
        {
            errs.push(e);
        }
        if let Err(e) = self.http_overlay.start(
            &http_overlay::HttpOverlayConfig::from_settings(settings, token),
            host,
        ) {
            errs.push(e);
        }
        errs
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
                record: WinrateSummary { w: 3, l: 1 },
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
                owner_dbf_id: 90749,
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
        assert_eq!(host.winrate_summary(), WinrateSummary { w: 0, l: 0 });
        assert!(host.deck_vm().is_none());
    }

    /// 全部关掉时 `sync()` 不报错、状态全是默认值、`stop_all()` 可重复调用。
    #[tokio::test]
    async fn sync_with_everything_disabled_is_a_no_op() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::default());
        let settings = hm_core::types::AppSettings::default();
        let mut integrations = super::Integrations::default();
        let errs = integrations.sync(&settings, &host, "0123456789abcdef0123456789abcdef");
        assert!(errs.is_empty(), "三个开关都是关的，不该有错：{errs:?}");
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

    #[test]
    fn host_is_object_safe_and_shareable() {
        let host: Arc<dyn IntegrationHost> = Arc::new(StubHost::with_deck());
        let cloned = Arc::clone(&host);
        assert_eq!(cloned.winrate_summary(), WinrateSummary { w: 3, l: 1 });
        assert_eq!(
            cloned.deck_vm().map(|d| d.name),
            Some("测试卡组".to_owned())
        );
    }
}
