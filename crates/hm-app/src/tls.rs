//! 进程级 rustls 加密实现。
//!
//! 本进程的 rustls 同时开着两套加密实现：`aws-lc-rs`（reqwest 的 `rustls` 特性带进来，也是
//! reqwest 在「进程没装默认」时自己用的那套）与 `ring`（Twitch 的 tokio-rustls、OBS `wss://` 的
//! tokio-websockets）。两套都开时 rustls 无法自动选定，走 `ClientConfig::builder()` 的代码
//! （tokio-websockets 的 `Connector::new()`）在没人装默认时直接 panic。
//!
//! 旧实现在第一次连 `wss://` 之前才懒装 `ring`：此后新建的 reqwest 客户端（系统代理一变就
//! 自动重建，见 `stores::Stores::http`）也改用 `ring`，同一安装、同一会话里卡库 / 云统计 / 卡图的
//! TLS 握手特征取决于「之前连没连过 wss、之后换没换过网」。
//!
//! 现在由 [`crate::run`] 在建 `tauri::Builder` 之前统一装 **aws-lc-rs**：与 reqwest 自带的默认完全
//! 同一套（`reqwest::async_impl::client::default_rustls_crypto_provider`），出网行为对所有用户不变；
//! OBS `wss://` 随之也走 aws-lc-rs。Twitch 仍显式 `builder_with_provider(ring)`，不受进程默认影响。
//! 诊断包 `environment.txt` 的 `tlsProvider` 行记这里装上的是什么（[`process_crypto_provider_name`](crate::tls::process_crypto_provider_name)）。

use std::sync::OnceLock;

use tokio_rustls::rustls::crypto::{aws_lc_rs, CryptoProvider};

/// 启动时安装的加密实现名（诊断包口径）。
pub const TLS_PROVIDER_AWS_LC_RS: &str = "aws-lc-rs";
/// 进程默认已被别处先装上（不是本模块装的）：只记不改。
pub const TLS_PROVIDER_PREINSTALLED: &str = "preinstalled";
/// 还没人装过进程默认（`run()` 之外的入口，例如单测进程）。
pub const TLS_PROVIDER_NONE: &str = "none";

static INSTALLED: OnceLock<&'static str> = OnceLock::new();

/// 装进程级 rustls 默认加密实现（aws-lc-rs），返回生效的实现名。幂等：只有第一次调用真正安装。
///
/// 必须早于任何出网（reqwest 建客户端时取进程默认）与任何 `wss://` 连接；生产由 [`crate::run`]
/// 最先调用。单测里要连 `wss://` 的用例自己先调一次。
pub fn install_process_crypto_provider() -> &'static str {
    INSTALLED.get_or_init(|| {
        if CryptoProvider::get_default().is_some() {
            return TLS_PROVIDER_PREINSTALLED;
        }
        match aws_lc_rs::default_provider().install_default() {
            Ok(()) => TLS_PROVIDER_AWS_LC_RS,
            // 并发时另一方先装好：结果同样可用，只是不是本模块装的
            Err(_) => TLS_PROVIDER_PREINSTALLED,
        }
    })
}

/// 当前进程默认加密实现的名字（诊断包 `environment.txt` 的 `tlsProvider` 行）。
#[must_use]
pub fn process_crypto_provider_name() -> &'static str {
    match INSTALLED.get().copied() {
        Some(name) => name,
        None if CryptoProvider::get_default().is_some() => TLS_PROVIDER_PREINSTALLED,
        None => TLS_PROVIDER_NONE,
    }
}

#[cfg(test)]
mod tests {
    use tokio_rustls::rustls::crypto::CryptoProvider;

    use super::{
        install_process_crypto_provider, process_crypto_provider_name, TLS_PROVIDER_AWS_LC_RS,
    };

    /// `run()` 的初始化函数执行后进程默认加密实现已就位，且就是 aws-lc-rs（与 reqwest
    /// 自带的默认同一套）；重复调用不改变结果。本进程里除本函数外没有任何代码装进程默认
    /// （Twitch 用 `builder_with_provider`，OBS 的懒装已删），所以名字恒为 aws-lc-rs。
    #[test]
    fn install_sets_a_process_default_and_is_idempotent() {
        assert_eq!(install_process_crypto_provider(), TLS_PROVIDER_AWS_LC_RS);
        assert!(CryptoProvider::get_default().is_some());
        assert_eq!(install_process_crypto_provider(), TLS_PROVIDER_AWS_LC_RS);
        assert_eq!(process_crypto_provider_name(), TLS_PROVIDER_AWS_LC_RS);
    }

    /// 源码锁白名单：TLS 加密实现单一来源（进程级 aws-lc-rs 在任何 reqwest / wss 客户端建出之前装好、OBS 不再懒装）属安全不变量；`run()` 起真事件循环，单测驱动不了。
    /// `run()` 在建 `tauri::Builder` 之前装进程默认（此后所有 reqwest 客户端与 `wss://`
    /// 都用同一套）；OBS 的 `wss://` 路径不再懒装（生产代码里没有 `install_default`）。
    #[test]
    fn run_installs_provider_before_builder_and_obs_no_longer_installs_lazily() {
        let lib = include_str!("lib.rs");
        let run = lib
            .split("pub fn run() {")
            .nth(1)
            .expect("lib.rs 里找不到 run()");
        let install = run
            .find("tls::install_process_crypto_provider()")
            .expect("run() 没有安装进程级 TLS 加密实现");
        let builder = run
            .find("tauri::Builder::default()")
            .expect("run() 里找不到 tauri::Builder::default()");
        assert!(install < builder, "必须在建 tauri::Builder 之前安装");

        let obs = include_str!("integrations/obs.rs");
        let prod = obs.split("\n#[cfg(test)]\nmod tests").next().unwrap_or(obs);
        assert!(
            !prod.contains("install_default"),
            "OBS 的 wss:// 路径不得再懒装进程默认（IR2-J-07）"
        );
        assert!(!prod.contains("ensure_tls_crypto_provider"));
    }
}
