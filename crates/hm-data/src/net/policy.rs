//! 受限 fetch 的**策略纯函数**（TS：`archive/electron-ts:src/main/fetchSafe.ts`）。
//!
//! 这里一行网络 IO 都没有：重定向白名单、重试判据、退避时长、代理规则
//! 全是可单测的纯函数。真正发请求的那一层在 [`super::http_client`]。
//!
//! # 为什么重定向要自己跟
//!
//! `redirect: 'follow'` 不校验目标（规格 D-13）：公开数据源一旦被劫持 / 配错，
//! 请求会连同 UA 一起跟到任意主机去。这里改成 `redirect: 'manual'` + 逐跳校验：
//!
//! - 目标必须是 **https**；
//! - 主机名必须是**原主机**或调用方显式列出的白名单（[`FetchPolicy::redirect_hosts`]）；
//! - 最多 [`MAX_REDIRECTS`] 跳。
//!
//! # 什么值得重试
//!
//! 确定性失败不重试：4xx（**除 408 / 429**）、重定向目标被拒、体积超限。
//! 其余（网络错误、超时、5xx、3xx 异常）按 500ms → 1s → 2s … 封顶 30s 指数退避。

use std::time::Duration;

use hm_core::types::ProxyMode;
use url::Url;

/// 出站请求统一 UA（TS `HEARTHMATE_USER_AGENT`）。
///
/// 公开数据源使用礼仪：可被上游识别与联系。
pub const HEARTHMATE_USER_AGENT: &str = "Mozilla/5.0 HearthMate";

/// 重试退避基数（TS `DEFAULT_RETRY_BASE_DELAY_MS`）。
pub const DEFAULT_RETRY_BASE_DELAY_MS: u64 = 500;
/// 数据源请求单次尝试的缺省超时。
pub const DEFAULT_FETCH_TIMEOUT_MS: u64 = 15_000;
/// 退避上限（TS `MAX_RETRY_DELAY_MS`）。
pub const MAX_RETRY_DELAY_MS: u64 = 30_000;
/// 总尝试次数上限（TS `MAX_ATTEMPTS_CAP`）。
pub const MAX_ATTEMPTS_CAP: u32 = 10;
/// 重定向最大跳数（TS `MAX_REDIRECTS`）。
pub const MAX_REDIRECTS: u32 = 5;
/// 视为重定向的状态码（TS `REDIRECT_STATUSES`）。
pub const REDIRECT_STATUSES: [u16; 5] = [301, 302, 303, 307, 308];
/// 4xx 里仍值得重试的状态：408 超时、429 限流（TS `RETRYABLE_CLIENT_STATUSES`）。
pub const RETRYABLE_CLIENT_STATUSES: [u16; 2] = [408, 429];

/// 受限 fetch 的策略（TS `FetchPolicy`）。
///
/// 单次尝试的超时与响应体积上限不在这里：传输层直接按
/// [`HttpRequest`](super::http_client::HttpRequest) 的字段执行。
#[derive(Debug, Clone)]
pub struct FetchPolicy {
    /// 允许跟随重定向到的**额外**主机名（小写）。缺省只跟随回初始主机的 https 重定向。
    pub redirect_hosts: Vec<String>,
    /// `User-Agent` 请求头。
    pub user_agent: Option<String>,
    /// 额外请求头；与 `user_agent` 合并（显式 headers 优先）。
    pub headers: Vec<(String, String)>,
    /// 总尝试次数（1 = 不重试）；上限 [`MAX_ATTEMPTS_CAP`]。
    pub max_attempts: u32,
    /// 重试指数退避基数。
    pub retry_base_delay_ms: u64,
}

impl Default for FetchPolicy {
    fn default() -> Self {
        Self {
            redirect_hosts: Vec::new(),
            user_agent: Some(HEARTHMATE_USER_AGENT.to_string()),
            headers: Vec::new(),
            max_attempts: 1,
            retry_base_delay_ms: DEFAULT_RETRY_BASE_DELAY_MS,
        }
    }
}

impl FetchPolicy {
    /// 合并后的请求头（TS `fetchAttempt` 里的 `headers` 构造）：显式 headers 覆盖 UA。
    #[must_use]
    pub fn merged_headers(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        if let Some(ua) = self.user_agent.as_ref().filter(|u| !u.is_empty()) {
            out.push(("User-Agent".to_string(), ua.clone()));
        }
        for (name, value) in &self.headers {
            match out
                .iter_mut()
                .find(|(existing, _)| existing.eq_ignore_ascii_case(name))
            {
                Some(slot) => slot.1 = value.clone(),
                None => out.push((name.clone(), value.clone())),
            }
        }
        out
    }

    /// 夹紧后的尝试次数（TS `sanitizeAttempts`）：非法 / < 1 → 1；上限 10。
    #[must_use]
    pub fn attempts(&self) -> u32 {
        if self.max_attempts < 1 {
            return 1;
        }
        self.max_attempts.min(MAX_ATTEMPTS_CAP)
    }

    /// 夹紧后的退避基数（TS `sanitizeRetryDelay`）：上限 30s。
    #[must_use]
    pub fn retry_base_delay(&self) -> u64 {
        self.retry_base_delay_ms.min(MAX_RETRY_DELAY_MS)
    }

    /// 第 `attempt` 次失败后的等待时长（`attempt` 从 1 开始；TS `baseDelay * 2 ** (attempt - 1)`）。
    #[must_use]
    pub fn backoff(&self, attempt: u32) -> Duration {
        Duration::from_millis(crate::backoff::doubling_ms(
            self.retry_base_delay(),
            attempt,
            MAX_RETRY_DELAY_MS,
        ))
    }
}

/// 取数失败。`Status` 的 `Display` 与 TS 的 `HttpStatusError` 逐字一致（`HTTP 404`）；
/// [`retryable`] 按变体判是否重试。
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    /// 非 2xx（含耗尽跳数的重定向）。
    #[error("HTTP {0}")]
    Status(u16),
    /// 声明或实际体积超过 `max_bytes`。消息前缀 `response too large` 与 TS 一致。
    #[error("response too large ({actual} > {limit})")]
    TooLarge { actual: u64, limit: u64 },
    /// 重定向目标被拒（非 https / 主机不在白名单 / URL 非法 / 带 userinfo）。
    #[error("redirect target rejected: {0}")]
    RedirectRejected(String),
    /// 超时。
    #[error("request timed out")]
    Timeout,
    /// 传输层错误（DNS / 连接 / 断流…）。
    #[error("network error: {0}")]
    Network(String),
}

impl HttpError {
    /// 界面短因的类别：超时与连不上各是一类；其余（`HTTP 503` 这类状态码、体积超限、重定向被拒）判不出，界面按原文兜底。
    #[must_use]
    pub fn err_kind(&self) -> hm_core::err_kind::ErrKind {
        use hm_core::err_kind::ErrKind;
        match self {
            HttpError::Timeout => ErrKind::Timeout,
            HttpError::Network(_) => ErrKind::Net,
            HttpError::Status(_) | HttpError::TooLarge { .. } | HttpError::RedirectRejected(_) => {
                ErrKind::Other
            }
        }
    }
}

/// 确定性失败不重试（TS `retryable`）：4xx（除 408 / 429）、重定向目标被拒、体积超限。
#[must_use]
pub fn retryable(error: &HttpError) -> bool {
    match error {
        // 重定向被拒 / 体积超限是配置或数据问题（NET-09）：重试只会得到同样的结果，
        // 流式读体超限时还会把最多 `max_bytes` 的正文再下载一遍
        HttpError::RedirectRejected(_) | HttpError::TooLarge { .. } => false,
        HttpError::Status(status) => {
            *status < 400 || *status >= 500 || RETRYABLE_CLIENT_STATUSES.contains(status)
        }
        HttpError::Timeout | HttpError::Network(_) => true,
    }
}

/// 该状态码是不是重定向（TS `REDIRECT_STATUSES.has`）。
#[must_use]
pub fn is_redirect_status(status: u16) -> bool {
    REDIRECT_STATUSES.contains(&status)
}

/// 重定向目标校验（TS `redirectTarget`）：https、`from` 的主机或白名单主机、不带 userinfo。
///
/// `location` 可以是相对路径，按 `from` 解析。多跳跟随走 `redirect_target_from_origin`，主机基准固定为初始 URL。
///
/// # Errors
/// URL 非法、协议不是 https、主机不在允许集合里，或带 userinfo。
pub fn redirect_target(
    from: &str,
    location: &str,
    policy: &FetchPolicy,
) -> Result<String, HttpError> {
    let origin = Url::parse(from).map_err(|_| HttpError::RedirectRejected("bad origin".into()))?;
    let target = origin
        .join(location)
        .map_err(|_| HttpError::RedirectRejected("invalid redirect target".into()))?;
    let host = target.host_str().unwrap_or("").to_ascii_lowercase();
    let mut allowed: Vec<String> = vec![origin.host_str().unwrap_or("").to_ascii_lowercase()];
    allowed.extend(policy.redirect_hosts.iter().map(|h| h.to_ascii_lowercase()));
    if target.scheme() != "https"
        || !allowed.contains(&host)
        || !target.username().is_empty()
        || target.password().is_some()
    {
        return Err(HttpError::RedirectRejected(host));
    }
    Ok(target.to_string())
}

/// 多跳重定向始终以最初请求的主机为白名单基准，相对路径仍按当前 URL 解析。
#[cfg(any(feature = "reqwest-client", test))]
pub(super) fn redirect_target_from_origin(
    initial: &str,
    from: &str,
    location: &str,
    policy: &FetchPolicy,
) -> Result<String, HttpError> {
    let target = Url::parse(from)
        .ok()
        .and_then(|current| current.join(location).ok())
        .ok_or_else(|| HttpError::RedirectRejected("invalid redirect target".into()))?;
    redirect_target(initial, target.as_str(), policy)
}

/* ───────────────────────── 代理设置（M4） ───────────────────────── */

/// 代理模式（TS `PROXY_MODES`）。
pub const PROXY_MODES: [&str; 3] = ["system", "direct", "manual"];

/// 本机地址永远绕过代理（OBS / 自建 http overlay）（TS `PROXY_BYPASS_RULES`）。
pub const PROXY_BYPASS_RULES: &str = "<local>;127.0.0.1;localhost;[::1]";

/// 手动代理地址清洗（TS `sanitizeProxyUrl`）。
///
/// 先过设置页即时校验的同一份判定 [`ProxyMode::manual_url_valid`]，不过的是空串（界面同时提示地址无效）；
/// 过了再按 `Url::parse` 规范化：scheme 小写，只留主机与非默认端口。
/// **凭据不进代理规则**：Chromium 的 `proxyRules` 不接受 `user:pass`，
/// 写进去整条规则会被忽略。
#[must_use]
pub fn sanitize_proxy_url(raw: &str) -> String {
    if !ProxyMode::manual_url_valid(raw) {
        return String::new();
    }
    parse_proxy_rules(raw.trim()).unwrap_or_default()
}

/// 去过首尾空白的地址按 `Url::parse` 读成代理规则 `scheme://host[:port]`：没写 scheme 的补 `http://`；解析不了、
/// scheme 不是 `http` / `https` / `socks4` / `socks5` 或没有主机时为 `None`。
fn parse_proxy_rules(trimmed: &str) -> Option<String> {
    let has_scheme = trimmed.split_once("://").is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && scheme
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'.' | b'-'))
    });
    let with_scheme = if has_scheme {
        trimmed.to_string()
    } else {
        format!("http://{trimmed}")
    };
    let url = Url::parse(&with_scheme).ok()?;
    let scheme = url.scheme().to_ascii_lowercase();
    if !["http", "https", "socks4", "socks5"].contains(&scheme.as_str()) {
        return None;
    }
    let host = url.host_str().filter(|h| !h.is_empty())?;
    Some(match url.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    })
}

/// 代理配置（TS `ProxyConfig`，对应 Electron `session.setProxy` 入参）。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProxyConfig {
    /// `direct` / `system`；有 `proxy_rules` 时为 `None`。
    pub mode: Option<&'static str>,
    /// 手动代理规则。
    pub proxy_rules: Option<String>,
    /// 绕过规则。
    pub proxy_bypass_rules: Option<String>,
}

/// 设置项 → 代理配置（TS `resolveProxyConfig`）。
///
/// **manual 但地址非法时退回 system**：宁可走系统代理，也不要把出网整条掐断。
#[must_use]
pub fn resolve_proxy_config(mode: Option<&str>, url: Option<&str>) -> ProxyConfig {
    if mode == Some("direct") {
        return ProxyConfig {
            mode: Some("direct"),
            ..ProxyConfig::default()
        };
    }
    if mode == Some("manual") {
        let rules = sanitize_proxy_url(url.unwrap_or(""));
        if !rules.is_empty() {
            return ProxyConfig {
                mode: None,
                proxy_rules: Some(rules),
                proxy_bypass_rules: Some(PROXY_BYPASS_RULES.to_string()),
            };
        }
    }
    ProxyConfig {
        mode: Some("system"),
        ..ProxyConfig::default()
    }
}

/// Chromium 口径的绕过串（[`PROXY_BYPASS_RULES`]，`;` 分隔）→ reqwest `NoProxy::from_string`
/// 口径（CR-37）。
///
/// reqwest 按 `,` 切；原样传分号串会被当成**一个**域名，本机地址（OBS / 自建覆盖页）
/// 也走代理。逐条换算：
/// - `<local>`（Chromium：不含点的主机名）reqwest 没有对应物，丢弃——`localhost` 已单列；
/// - `[::1]` 去方括号：reqwest 按 `IpAddr` 解析条目，带括号会落进域名表、永不命中。
#[must_use]
pub fn reqwest_no_proxy_list(chromium_rules: &str) -> String {
    chromium_rules
        .split([';', ','])
        .map(str::trim)
        .filter(|rule| !rule.is_empty() && *rule != "<local>")
        .map(|rule| {
            rule.strip_prefix('[')
                .and_then(|r| r.strip_suffix(']'))
                .unwrap_or(rule)
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// 手动代理地址（[`sanitize_proxy_url`] 的产物）→ 交给 reqwest 的代理 URL（CR-37）。
///
/// Chromium 的 `socks5://` 由代理端解析域名；reqwest 的 `socks5://` 是本地解析，
/// 要写成 `socks5h://` 才同口径（内网 DNS 解析不了外网域名的环境里，本地解析直接失败）。
/// 其余协议原样。
#[must_use]
pub fn reqwest_proxy_url(rules: &str) -> String {
    match rules.strip_prefix("socks5://") {
        Some(rest) => format!("socks5h://{rest}"),
        None => rules.to_string(),
    }
}

/// 设置页展示用：当前生效的代理口径一句话（TS `proxyConfigSummary`）。
#[must_use]
pub fn proxy_config_summary(config: &ProxyConfig) -> String {
    if let Some(rules) = &config.proxy_rules {
        return rules.clone();
    }
    if config.mode == Some("direct") {
        "direct".to_string()
    } else {
        "system".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_host_https_redirects_are_allowed() {
        let policy = FetchPolicy::default();
        assert_eq!(
            redirect_target("https://a.example/x", "/y", &policy).expect("同主机相对跳转"),
            "https://a.example/y"
        );
        assert_eq!(
            redirect_target("https://a.example/x", "https://a.example/z", &policy)
                .expect("同主机绝对跳转"),
            "https://a.example/z"
        );
    }

    #[test]
    fn cross_host_and_plain_http_redirects_are_rejected() {
        let policy = FetchPolicy::default();
        assert!(redirect_target("https://a.example/x", "https://evil.example/", &policy).is_err());
        assert!(redirect_target("https://a.example/x", "http://a.example/", &policy).is_err());
        // 显式白名单才放行
        let allowed = FetchPolicy {
            redirect_hosts: vec!["CDN.Example".into()],
            ..FetchPolicy::default()
        };
        assert_eq!(
            redirect_target("https://a.example/x", "https://cdn.example/f", &allowed)
                .expect("白名单主机"),
            "https://cdn.example/f"
        );
    }

    #[test]
    fn redirects_can_return_from_cdn_to_original_host() {
        let policy = FetchPolicy {
            redirect_hosts: vec!["cdn.example".into()],
            ..FetchPolicy::default()
        };
        let initial = "https://api.example/start";
        let cdn =
            redirect_target_from_origin(initial, initial, "https://cdn.example/path/file", &policy)
                .unwrap();
        assert_eq!(
            redirect_target_from_origin(initial, &cdn, "next", &policy).unwrap(),
            "https://cdn.example/path/next"
        );
        assert_eq!(
            redirect_target_from_origin(initial, &cdn, initial, &policy).unwrap(),
            initial
        );
        assert!(
            redirect_target_from_origin(initial, &cdn, "https://evil.example/", &policy).is_err()
        );
        assert!(redirect_target_from_origin(
            initial,
            &cdn,
            "https://user:secret@api.example/",
            &policy
        )
        .is_err());
    }

    #[test]
    fn retry_matrix_skips_deterministic_failures() {
        assert!(!retryable(&HttpError::Status(404)));
        assert!(!retryable(&HttpError::Status(403)));
        assert!(retryable(&HttpError::Status(408)));
        assert!(retryable(&HttpError::Status(429)));
        assert!(retryable(&HttpError::Status(500)));
        assert!(retryable(&HttpError::Status(302)));
        assert!(retryable(&HttpError::Timeout));
        assert!(retryable(&HttpError::Network("boom".into())));
        // NET-09：配置 / 数据问题，重试结果不变
        assert!(!retryable(&HttpError::RedirectRejected(
            "evil.example".into()
        )));
        assert!(!retryable(&HttpError::TooLarge {
            actual: 2,
            limit: 1
        }));
    }

    #[test]
    fn backoff_doubles_then_caps() {
        let policy = FetchPolicy {
            max_attempts: 10,
            ..FetchPolicy::default()
        };
        assert_eq!(policy.backoff(1).as_millis(), 500);
        assert_eq!(policy.backoff(2).as_millis(), 1000);
        assert_eq!(policy.backoff(3).as_millis(), 2000);
        assert_eq!(policy.backoff(20).as_millis(), 30_000, "封顶 30s");
    }

    /// 收拢到 `crate::backoff` 之前本函数自己的公式（照原样抄在这里），各种基数下逐次对拍。
    #[test]
    fn backoff_agrees_with_the_former_formula() {
        let former = |base: u64, attempt: u32| {
            let shift = (attempt.saturating_sub(1)).min(20);
            base.saturating_mul(1u64 << shift).min(MAX_RETRY_DELAY_MS)
        };
        for base_ms in [0, 1, 7, 500, 29_999, 30_000, 45_000, u64::MAX] {
            let policy = FetchPolicy {
                retry_base_delay_ms: base_ms,
                ..FetchPolicy::default()
            };
            for attempt in (0..=70).chain([u32::MAX]) {
                assert_eq!(
                    policy.backoff(attempt),
                    Duration::from_millis(former(policy.retry_base_delay(), attempt)),
                    "base={base_ms} attempt={attempt}"
                );
            }
        }
    }

    #[test]
    fn attempts_are_clamped() {
        let mk = |n: u32| FetchPolicy {
            max_attempts: n,
            ..FetchPolicy::default()
        };
        assert_eq!(mk(0).attempts(), 1);
        assert_eq!(mk(1).attempts(), 1);
        assert_eq!(mk(99).attempts(), MAX_ATTEMPTS_CAP);
    }

    #[test]
    fn explicit_headers_win_over_the_default_ua() {
        let policy = FetchPolicy {
            headers: vec![("user-agent".into(), "Custom".into())],
            ..FetchPolicy::default()
        };
        assert_eq!(
            policy.merged_headers(),
            vec![("User-Agent".to_string(), "Custom".to_string())]
        );
    }

    #[test]
    fn proxy_url_sanitizing() {
        assert_eq!(
            sanitize_proxy_url("127.0.0.1:8080"),
            "http://127.0.0.1:8080"
        );
        assert_eq!(sanitize_proxy_url("socks5://h:1080"), "socks5://h:1080");
        assert_eq!(
            sanitize_proxy_url("http://user:pass@h:3128"),
            "http://h:3128",
            "凭据不进代理规则"
        );
        assert_eq!(sanitize_proxy_url("ftp://h"), "");
        assert_eq!(sanitize_proxy_url("   "), "");
        assert_eq!(sanitize_proxy_url(&"x".repeat(600)), "");
    }

    /// 写在主机前的各种前缀：四种 scheme 与大小写、没写 scheme、写错的 scheme、少斜杠 / 多斜杠 / 反斜杠、scheme 里夹 tab。
    const SCHEMES: &[&str] = &[
        "",
        "http://",
        "https://",
        "socks4://",
        "socks5://",
        "HTTP://",
        "hTtPs://",
        "SOCKS5://",
        "Socks4://",
        "ftp://",
        "socks5h://",
        "socks://",
        "http:",
        "http:/",
        "http:///",
        "http:\\\\",
        "socks5:///",
        "1http://",
        "ht\ttp://",
        "//",
    ];
    const USERINFO: &[&str] = &[
        "",
        "u@",
        "u:p@",
        "@",
        ":@",
        "a@b@",
        "us er@",
        "用户:密码@",
        "u%40x@",
        "[::1]@",
        "u\\p@",
    ];
    /// 两边逐例同结论的主机：域名、IPv4 的进制 / 段数 / 越界、IPv6 与方括号、百分号、禁用字符、控制符、空主机。
    const HOSTS: &[&str] = &[
        "h",
        "proxy.local",
        "PROXY.Local",
        "a-b_c",
        "a..b",
        ".",
        "h.",
        ".h",
        "1..",
        "a\"b",
        "a{b}",
        "a`b",
        "a*b",
        "-",
        "",
        "127.0.0.1",
        "127.0.0.1.",
        "127.0.0.1..",
        "1.2.3.256",
        "1.256.3",
        "1.2.3",
        "1",
        "4294967295",
        "4294967296",
        "0x7f.1",
        "0X7F.0.0.1",
        "0x",
        "0xg",
        "08",
        "07",
        "00",
        "09.1",
        "1.2.3.4.5",
        "a.1",
        "1.a",
        "a.0x1",
        "99999999999999999999",
        "[::1]",
        "[::]",
        "[1:2]",
        "[zz]",
        "[::1",
        "::1",
        "[fe80::1%25eth0]",
        "[::ffff:1.2.3.4]",
        "[::ffff:1.2.3]",
        "[::ffff:01.2.3.4]",
        "[::ffff:256.2.3.4]",
        "[1:2:3:4:5:6:7:8]",
        "[1:2:3:4:5:6:7:8:9]",
        "[1:2:3:4:5:6:7::]",
        "[::1:2:3:4:5:6:7]",
        "[1:2:3:4:5:6:1.2.3.4]",
        "[1:2:3:4:5:6:7:1.2.3.4]",
        "[1::2::3]",
        "[12345::]",
        "[1:]",
        "[:1]",
        "[::1]x",
        "x[::1]",
        "a[b]",
        "a]b",
        "[]",
        "[",
        "a b",
        "a<b",
        "a>b",
        "a^b",
        "a|b",
        "a\\b",
        "a%20b",
        "a%2eb",
        "%41",
        "%31.2.3.4",
        "%zz",
        "%",
        "a%",
        "%7F",
        "%00",
        "%3a",
        "%5B::1%5D",
        "xn",
        "a\u{1}b",
        "a\u{7f}b",
        "a\u{0}b",
        "a\u{b}b",
        "a\u{a0}b",
    ];
    /// http / https 主机位上要查 IDNA 映射表才判得准的主机：非 ASCII（含百分号解出来的）与 `xn--` 标签。
    const IDNA_HOSTS: &[&str] = &[
        "例子",
        "é",
        "a\u{3000}b",
        "ÄÖ",
        "xn--fsq",
        "XN--abc",
        "xn--",
        "a.xn--fsq",
        "xn--zz",
        "%E4%BE%8B",
        "%C3%A9",
        "a%C3%A9",
    ];
    const PORTS: &[&str] = &[
        "",
        ":",
        ":0",
        ":80",
        ":443",
        ":1080",
        ":65535",
        ":65536",
        ":000080",
        ":0000065535",
        ":0000065536",
        ":99999",
        ":-1",
        ":8a",
        ":８０",
        ": 80",
        "::80",
        ":80:",
    ];
    const TAILS: &[&str] = &[
        "", "/", "/path", "?q=1", "#frag", "/p?q=1#f", "\\x", "/a@b", "\\@x", "?@x", "#@x",
    ];

    /// 只走 `Url::parse` 的口径：清洗前不先过共享判定。
    fn url_accepts(raw: &str) -> bool {
        let t = raw.trim();
        !t.is_empty() && t.len() <= 512 && parse_proxy_rules(t).is_some()
    }

    /// 共享判定为真 ⇔ 清洗结果非空，且与只走 `Url::parse` 同结论。
    fn same(input: &str) {
        let valid = ProxyMode::manual_url_valid(input);
        assert_eq!(valid, !sanitize_proxy_url(input).is_empty(), "{input:?}");
        assert_eq!(valid, url_accepts(input), "{input:?}");
    }

    /// 共享判定不收的，清洗结果一定为空。
    fn rejected(input: &str) {
        assert!(!ProxyMode::manual_url_valid(input), "{input:?}");
        assert!(sanitize_proxy_url(input).is_empty(), "{input:?}");
    }

    #[test]
    fn shared_check_matches_url_parse_on_scheme_host_port() {
        for scheme in SCHEMES {
            for host in HOSTS {
                for port in PORTS {
                    same(&format!("{scheme}{host}{port}"));
                }
            }
        }
    }

    #[test]
    fn shared_check_matches_url_parse_on_credentials_and_tails() {
        for scheme in SCHEMES {
            for host in HOSTS {
                for userinfo in USERINFO {
                    same(&format!("{scheme}{userinfo}{host}:80"));
                }
                for tail in TAILS {
                    same(&format!("{scheme}{host}{tail}"));
                    same(&format!("{scheme}{host}:1080{tail}"));
                }
            }
        }
    }

    /// `Url::parse` 读出的是 http / https 主机且带 `xn--` 标签（经 IDNA 转写）。
    fn idna_http_host(input: &str) -> bool {
        let rules = parse_proxy_rules(input.trim()).unwrap_or_default();
        (rules.starts_with("http://") || rules.starts_with("https://"))
            && rules
                .split(['/', '.', ':'])
                .any(|label| label.starts_with("xn--"))
    }

    /// 非 ASCII 主机与 `xn--` 标签：socks 下按不透明主机照收，与 `Url::parse` 同结论；http / https 的主机里一律不收，
    /// `Url::parse` 收下而共享判定不收的只有主机读成 `xn--` 标签的这一类（收紧的部分）。
    #[test]
    fn idna_hosts_are_rejected_only_at_http_hosts() {
        for scheme in SCHEMES {
            for host in IDNA_HOSTS {
                for port in PORTS {
                    for userinfo in ["", "u:p@"] {
                        for tail in ["", "/x", "\\x"] {
                            let input = format!("{scheme}{userinfo}{host}{port}{tail}");
                            if url_accepts(&input) && !ProxyMode::manual_url_valid(&input) {
                                assert!(idna_http_host(&input), "{input:?}");
                                rejected(&input);
                            } else {
                                same(&input);
                            }
                        }
                    }
                }
            }
        }
        for input in [
            "http://例子",
            "https://é:443/x",
            "u:p@例子.测试:8080",
            "http://xn--fsq",
            "http://%E4%BE%8B",
        ] {
            assert!(url_accepts(input), "{input:?}");
            rejected(input);
        }
        same("socks5://例子:1080");
        same("socks4://xn--fsq");
    }

    /// 首尾与串中的空白、控制符：首尾按 `str::trim` 去空白，解析器另剥末尾的 C0 与空格、无视串中的 tab / 换行。
    #[test]
    fn shared_check_matches_url_parse_on_whitespace() {
        const PADS: &[&str] = &[
            " ", "\t", "\n", "\r\n", "\u{a0}", "\u{3000}", "\u{85}", "\u{b}", "\u{c}", "\u{1}",
            "\u{0}", "\u{1f}", "\u{7f}",
        ];
        const BASES: &[&str] = &[
            "h:80",
            "http://h:80",
            "socks5://h:1080",
            "http://u:p@h:80/x?q#f",
            "socks5://[::1]:1080",
            "https://0x7f.1:443",
        ];
        for base in BASES {
            for pad in PADS {
                same(&format!("{pad}{base}"));
                same(&format!("{base}{pad}"));
                same(&format!("{pad}{base}{pad}"));
            }
            for (at, _) in base.char_indices().skip(1) {
                for pad in ["\t", "\n", "\r", " ", "\u{1}", "\u{7f}", "\u{a0}"] {
                    same(&format!("{}{pad}{}", &base[..at], &base[at..]));
                }
            }
        }
    }

    /// 512 的上限按去首尾空白后的 UTF-8 字节数：按 UTF-16 码元没超、按字节超了的同样不收。
    #[test]
    fn shared_check_counts_bytes_for_the_length_limit() {
        for n in [504, 505, 506] {
            same(&format!("http://{}", "a".repeat(n)));
            same(&format!("socks5://{}:1", "a".repeat(n - 4)));
        }
        same(&format!("  http://{}\t", "a".repeat(505)));
        let socks_512 = format!("socks5://{}a", "é".repeat(251));
        assert_eq!(socks_512.len(), 512);
        same(&socks_512);
        assert!(ProxyMode::manual_url_valid(&socks_512));
        let socks_513 = format!("{socks_512}a");
        assert!(socks_513.encode_utf16().count() <= 512);
        same(&socks_513);
        assert!(!ProxyMode::manual_url_valid(&socks_513));
        same(&"汉".repeat(300));
        same(&format!("socks5://{}", "汉".repeat(167)));
        same(&format!("socks5://{}", "汉".repeat(168)));
        rejected(&format!("http://{}a", "é".repeat(252)));
    }

    /// 随机拼的串（只用 ASCII、不出现 `xn--`）：与 `Url::parse` 逐例同结论。
    #[test]
    fn shared_check_matches_url_parse_on_random_ascii() {
        const ALPHABET: &[u8] = b"0123456789abhxXH.:/\\@[]%?# \t\n\r\x01\x7f-_<^|";
        let mut state = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for _ in 0..100_000 {
            let scheme = SCHEMES[(next() % SCHEMES.len() as u64) as usize];
            let len = (next() % 24) as usize;
            let tail: String = (0..len)
                .map(|_| char::from(ALPHABET[(next() % ALPHABET.len() as u64) as usize]))
                .collect();
            same(&format!("{scheme}{tail}"));
        }
    }

    #[test]
    fn bypass_rules_are_translated_for_reqwest() {
        // CR-37：reqwest 按逗号切，Chromium 口径的分号串整条当成一个「域名」→ 本机不绕过
        let list = reqwest_no_proxy_list(PROXY_BYPASS_RULES);
        let parts: Vec<&str> = list.split(',').map(str::trim).collect();
        assert!(parts.contains(&"127.0.0.1"), "{list}");
        assert!(parts.contains(&"localhost"), "{list}");
        assert!(
            parts.contains(&"::1"),
            "IPv6 去方括号才能被 IpAddr 解析：{list}"
        );
        assert!(!list.contains(';'), "{list}");
        assert!(!list.contains("<local>"), "reqwest 不认 <local>：{list}");
    }

    #[test]
    fn socks5_resolves_hostnames_on_the_proxy() {
        // Chromium 的 socks5:// 由代理端解析域名；reqwest 要写成 socks5h 才同口径
        assert_eq!(reqwest_proxy_url("socks5://h:1080"), "socks5h://h:1080");
        assert_eq!(reqwest_proxy_url("socks4://h:1080"), "socks4://h:1080");
        assert_eq!(reqwest_proxy_url("http://h:1"), "http://h:1");
    }

    #[test]
    fn manual_with_a_bad_url_falls_back_to_system() {
        assert_eq!(
            resolve_proxy_config(Some("manual"), Some("nonsense://")),
            ProxyConfig {
                mode: Some("system"),
                ..ProxyConfig::default()
            },
            "宁可走系统代理，也不要把出网整条掐断"
        );
        assert_eq!(
            resolve_proxy_config(Some("direct"), None).mode,
            Some("direct")
        );
        let manual = resolve_proxy_config(Some("manual"), Some("h:1"));
        assert_eq!(manual.proxy_rules.as_deref(), Some("http://h:1"));
        assert_eq!(
            manual.proxy_bypass_rules.as_deref(),
            Some(PROXY_BYPASS_RULES)
        );
        assert_eq!(proxy_config_summary(&manual), "http://h:1");
    }
}
