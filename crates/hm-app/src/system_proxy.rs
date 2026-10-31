//! 代理「跟随系统」：Windows 上按 WinHTTP 解析 PAC / WPAD、按请求地址取代理（IR2-D-02）。
//!
//! 装配点是 [`crate::stores::build_http_client`]：`proxyMode = system` 时经 [`system_mode_proxy`] 取一个
//! `reqwest::Proxy`，没有就沿用 reqwest 的系统代理匹配器。
//!
//! | 平台 / 情形 | 「跟随系统」怎么取代理 |
//! | --- | --- |
//! | Windows | `WinHttpGetIEProxyConfigForCurrentUser` 读自动检测 / 设置脚本 / 固定代理 / 绕过表，得出 [`SystemProxyPlan`](hm_data::net::system_proxy::SystemProxyPlan)；接成 `reqwest::Proxy::custom`，逐地址解析（`SystemProxyResolver`） |
//! | Windows，进程环境里设了 `HTTP(S)_PROXY` / `ALL_PROXY` | 沿用 reqwest（环境变量优先，与改造前一致） |
//! | Windows，读 IE 设置失败 | 沿用 reqwest（注册表 `ProxyEnable` / `ProxyServer` / `ProxyOverride`） |
//! | 其它平台 | 沿用 reqwest（环境变量），**行为不变** |
//!
//! 优先级（WPAD → PAC → 固定代理 → 直连，自动来源成功即以脚本结果为准，全失败才回落固定代理；本机地址恒直连）
//! 与全部解析 / 匹配规则是纯函数，见 [`hm_data::net::system_proxy`]；缓存、解析线程与失败退避见子模块
//! `resolver`（`SystemProxyResolver`，Linux 上也编、也测）；FFI 在子模块 `winhttp`（`cfg(windows)`）。
//!
//! # 诊断
//!
//! [`proxy_route_report`]：当前出网口径一句话，写进诊断包 `environment.txt` 的 `proxyRoute` 行——
//! 「跟随系统」这次走的是 WPAD、PAC、固定代理还是直连、为哪个地址、自动来源失败了几次（WinHTTP 错误码）。
//! 路由变化与自动来源失败另写 `[net]` 日志。

use std::sync::{Mutex, PoisonError};

#[cfg(all(feature = "reqwest-net", any(windows, test)))]
mod resolver;
#[cfg(all(windows, feature = "reqwest-net"))]
mod winhttp;

#[cfg(all(feature = "reqwest-net", any(windows, test)))]
pub use resolver::{AutoProxyBackend, AutoProxyFailure, SystemProxyResolver};

/// 诊断摘要（最近一次建取数客户端或「跟随系统」路由变化时写）。
static ROUTE_REPORT: Mutex<String> = Mutex::new(String::new());

/// 当前出网口径一句话（诊断包 `environment.txt` 的 `proxyRoute`）：`direct`、`manual http://h:p`、
/// `system route=pac proxy=PROXY p:3128 target=https://… plan=… pac=fail×1(12167)` 等；还没建过客户端为
/// `(unbuilt)`。
#[must_use]
pub fn proxy_route_report() -> String {
    let report = ROUTE_REPORT.lock().unwrap_or_else(PoisonError::into_inner);
    if report.is_empty() {
        "(unbuilt)".to_string()
    } else {
        report.clone()
    }
}

/// 改写诊断摘要。
pub fn set_proxy_route_report(text: String) {
    *ROUTE_REPORT.lock().unwrap_or_else(PoisonError::into_inner) = text;
}

/// 把解析器接成 reqwest 的逐地址代理回调（reqwest 只给回调 `scheme://host[:port]`）。
///
/// 注意：自定义代理会关掉 reqwest 的系统代理匹配器（`ClientBuilder::proxy`），解析器要自己管全部来源。
#[cfg(all(feature = "reqwest-net", any(windows, test)))]
#[must_use]
pub fn reqwest_proxy(resolver: std::sync::Arc<SystemProxyResolver>) -> reqwest::Proxy {
    reqwest::Proxy::custom(move |url| {
        resolver.proxy_for(url.scheme(), url.host_str().unwrap_or(""), url.port())
    })
}

/// 「跟随系统」时给取数客户端的代理；`None` = 沿用 reqwest 的系统代理匹配器。见[模块头](self)的表。
#[cfg(all(windows, feature = "reqwest-net"))]
#[must_use]
pub fn system_mode_proxy() -> Option<reqwest::Proxy> {
    use hm_data::net::system_proxy::env_proxy_configured;
    if env_proxy_configured(|name| std::env::var(name).ok()) {
        tracing::info!("[net] 跟随系统代理：进程环境里设了代理变量，沿用 reqwest 的环境变量口径（不走 WinHTTP）");
        set_proxy_route_report(
            "system route=env (HTTP_PROXY / HTTPS_PROXY / ALL_PROXY via reqwest)".to_string(),
        );
        return None;
    }
    let Some(config) = winhttp::read_ie_proxy_config() else {
        tracing::warn!(
            "[net] 跟随系统代理：读不到 Windows 代理设置，沿用 reqwest 的注册表固定代理口径"
        );
        set_proxy_route_report(
            "system route=registry (IE settings unreadable, reqwest)".to_string(),
        );
        return None;
    };
    let plan = hm_data::net::system_proxy::SystemProxyPlan::from_ie(&config);
    tracing::info!("[net] 跟随系统代理：Windows 代理设置 = {}", plan.summary());
    set_proxy_route_report(format!("system plan={}", plan.summary()));
    let resolver = SystemProxyResolver::new(plan, winhttp::WinHttpBackend::default);
    // 让 PAC 下载 / WPAD 探测在第一个真实请求之前跑完（卡库更新通常是启动后的第一个出网请求）
    resolver.prewarm(hm_data::net::sources::DEFAULT_CARDS_API_BASE);
    Some(reqwest_proxy(resolver))
}

/// 「跟随系统」时给取数客户端的代理。非 Windows：一律沿用 reqwest（环境变量），行为不变。
#[cfg(all(not(windows), feature = "reqwest-net"))]
#[must_use]
pub fn system_mode_proxy() -> Option<reqwest::Proxy> {
    set_proxy_route_report("system route=env (reqwest)".to_string());
    None
}

/// 当前用户勾了「自动检测设置」（系统代理签名用：这一项不在 `Internet Settings` 的几个字符串值里，
/// 存在 `Connections\DefaultConnectionSettings` 的二进制块中，经 WinHTTP 读）。
#[cfg(all(windows, feature = "reqwest-net"))]
#[must_use]
pub fn ie_auto_detect() -> bool {
    winhttp::read_ie_proxy_config().is_some_and(|config| config.auto_detect)
}

/// 同上；没有出网实现时不必感知（取数客户端恒离线）。
#[cfg(all(windows, not(feature = "reqwest-net")))]
#[must_use]
pub fn ie_auto_detect() -> bool {
    false
}

#[cfg(all(test, feature = "reqwest-net"))]
mod tests {
    use super::*;
    use hm_data::net::system_proxy::{
        AutoProxyAnswer, AutoProxySource, IeProxyConfig, SystemProxyPlan,
    };
    use std::time::{Duration, Instant};

    /// 替身后端：PAC 对任何地址都答同一串。
    struct PacSays(String);

    impl AutoProxyBackend for PacSays {
        fn resolve(
            &mut self,
            _source: &AutoProxySource,
            _query_url: &str,
        ) -> Result<AutoProxyAnswer, AutoProxyFailure> {
            Ok(AutoProxyAnswer {
                direct: false,
                proxy: Some(self.0.clone()),
                bypass: None,
            })
        }
    }

    /// IR2-D-02：逐地址代理回调真的接进 reqwest——PAC 说走哪个代理，https 请求就向它发 CONNECT 隧道。
    #[test]
    fn pac_choice_reaches_reqwest_as_a_connect_tunnel() {
        use std::io::Read as _;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("监听");
        let port = listener.local_addr().expect("端口").port();
        listener.set_nonblocking(true).expect("非阻塞");
        let server = std::thread::spawn(move || {
            let deadline = Instant::now() + Duration::from_secs(8);
            while Instant::now() < deadline {
                if let Ok((mut conn, _)) = listener.accept() {
                    let _ = conn.set_nonblocking(false);
                    let _ = conn.set_read_timeout(Some(Duration::from_secs(3)));
                    let mut head = [0_u8; 64];
                    let n = conn.read(&mut head).unwrap_or(0);
                    return Some(String::from_utf8_lossy(&head[..n]).into_owned());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            None
        });
        let plan = SystemProxyPlan::from_ie(&IeProxyConfig {
            auto_config_url: Some("http://pac.invalid/proxy.pac".to_string()),
            ..IeProxyConfig::default()
        });
        let answer = format!("PROXY 127.0.0.1:{port}; DIRECT");
        let resolver = SystemProxyResolver::new(plan, move || PacSays(answer));
        let client = reqwest::blocking::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .proxy(reqwest_proxy(resolver))
            .timeout(Duration::from_secs(3))
            .build()
            .expect("客户端");
        let _ = client.get("https://example.invalid/").send();
        let head = server.join().expect("线程").unwrap_or_default();
        assert!(
            head.starts_with("CONNECT example.invalid:443 "),
            "应向 PAC 选中的代理发 CONNECT：{head:?}"
        );
    }

    #[test]
    fn route_report_is_replaced_whole() {
        set_proxy_route_report("direct".to_string());
        // 其它并行用例也会改写它：只断言读到的是某一次完整写入，不是拼接或空串
        let report = proxy_route_report();
        assert!(!report.is_empty());
        assert_ne!(report, "(unbuilt)");
    }
}
