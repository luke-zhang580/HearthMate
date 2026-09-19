//! # 外部集成：OBS 录像 / Twitch 聊天机器人 / OBS 浏览器源 HTTP 覆盖页 / 主播模式脱敏 / 密钥存储
//!
//! 对应 TS 的 `src/main/{obs,twitchBot,httpOverlay,mainIntegrations,streamerMode}.ts`
//! 与 `src/shared/streamer.ts`（规格 `docs/rust/00-架构与阶段.md` §3 倒数第四行）。
//!
//! ## 1. TS → Rust 对应表
//!
//! | TS 符号（文件:导出） | Rust 对应 | 备注 |
//! | --- | --- | --- |
//! | `mainIntegrations.ts:encryptSecretForDisk` / `decryptSecretFromDisk` | [`secrets`] 整模块 | `safeStorage` → `keyring`，见 §4 |
//! | `streamerMode.ts` + `shared/streamer.ts` | [`streamer`] 整模块 | 纯函数 |
//!
//! 未搬（属于别的包）：`mainIntegrations.ts` 里的 `MemoryReaderService` 编排（→ `hm-memory` /
//! W1-shell）、`applyNetworkFetch` / `applyProxySettings`（→ `hm-data::net`）、
//! `applyPendingSidecarEnrichment` / `applyMemoryArenaDeckFromReader`（→ W1-shell）。
//!
//! ## 5. 生命周期
//!
//! 三个集成都是 `start(settings, host) / stop() / status()` 三件套，由 W1-shell 的
//! `AppContext` 持有并在设置变更时重新 `start`。真值经 [`IntegrationHost`] 注入：
//! 本波次给的是 trait 与桩实现，W2 换成 hm-core 的 tracker / hm-data 的战绩库。

#![deny(unsafe_code)]

use hm_core::types::DeckVM;

pub mod streamer;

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
/// W2 装配时由 hm-app 的 `AppContext` 实现本 trait 并以 `Arc<dyn IntegrationHost>` 注入。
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
