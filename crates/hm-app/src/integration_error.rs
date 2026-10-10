//! 集成共享错误类型 [`IntegrationError`]（WP-2C W3 / P3-4：自 `integrations/mod.rs` 整段搬来）。
//!
//! 分层归 L0：只依赖 `std` 与 `thiserror`，不引用 crate 内任何模块。搬出来是为了让 L1 的
//! [`crate::secrets`]（`SecretStore` 的返回类型）不再经 `crate::integrations` 取错误类型——否则
//! settings → secrets → integrations → … 照样成环（WP-2C 方案 §7 第一条）。
//!
//! 老路径 `crate::integrations::IntegrationError` 经 `integrations/mod.rs` 的 `pub use` 照常解析，
//! `integrations/*` 内部调用方不改。变体、`Display` 文案与 [`IntegrationError::is_expected_state`]
//! 逐字未动。

/// 三个集成共享的错误类型。
///
/// 运行期一律 `Result`，不 `unwrap`（规格 §2.4）。
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum IntegrationError {
    /// OBS 地址不是本机且未 opt-in `obsAllowRemote`（A-18）。
    #[error("OBS 地址非本机且未开启 obsAllowRemote：{0}")]
    ObsRemoteBlocked(String),
    /// OBS 地址不是合法的 `ws://host:port` / `wss://host:port`（`wss` 走 TLS，IR-D-14）。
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

impl IntegrationError {
    /// 「预期态」（IR-D-12）：已经经 `AppState.hs` 的字段呈现给用户，不算设置副作用失败。
    ///
    /// | 变体 | 呈现在 |
    /// | --- | --- |
    /// | `ObsRemoteBlocked`（非本机地址且未 opt-in） | `hs.obsRemoteBlocked` |
    /// | `TwitchBadConfig`（频道 / 令牌还没填，或没过白名单） | `hs.twitchConnected = false` |
    /// | `HttpOverlayListen`（端口被占用等） | `hs.httpOverlayReady = false` |
    ///
    /// TS 的三个 `sync*` 用 try/catch 吞掉这些情形、只打 warn。Rust 旧实现让它们把整次同步标成
    /// 失败：刚打开 Twitch、还没填频道时，每改一次集成设置都弹「已保存，但部分功能未生效」。
    #[must_use]
    pub fn is_expected_state(&self) -> bool {
        matches!(
            self,
            Self::ObsRemoteBlocked(_) | Self::TwitchBadConfig | Self::HttpOverlayListen { .. }
        )
    }
}
