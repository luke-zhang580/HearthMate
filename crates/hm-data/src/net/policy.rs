//! 受限 fetch 的**策略纯函数**（TS：`archive/electron-ts:src/main/fetchSafe.ts`）。
//!
//! 这里一行网络 IO 都没有：重定向白名单、重试判据、退避时长、体积上限、代理规则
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
//! 确定性失败不重试：4xx（**除 408 / 429**）、外部取消、重定向目标被拒、体积超限。
//! 其余（网络错误、超时、5xx、3xx 异常）按 500ms → 1s → 2s … 封顶 30s 指数退避。

use std::time::Duration;

use url::Url;

/// 出站请求统一 UA（TS `HEARTHMATE_USER_AGENT`）。
///
/// 公开数据源使用礼仪：可被上游识别与联系。
pub const HEARTHMATE_USER_AGENT: &str = "Mozilla/5.0 HearthMate";

/// 重试退避基数（TS `DEFAULT_RETRY_BASE_DELAY_MS`）。
pub const DEFAULT_RETRY_BASE_DELAY_MS: u64 = 500;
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
#[derive(Debug, Clone)]
pub struct FetchPolicy {
    /// 单次尝试的超时（每次重试独立计时）；`None` = 不限时。
    pub timeout: Option<Duration>,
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
    /// 响应体积硬上限（字节）。
    pub max_bytes: usize,
}

impl Default for FetchPolicy {
    fn default() -> Self {
        Self {
            timeout: None,
            redirect_hosts: Vec::new(),
            user_agent: Some(HEARTHMATE_USER_AGENT.to_string()),
            headers: Vec::new(),
            max_attempts: 1,
            retry_base_delay_ms: DEFAULT_RETRY_BASE_DELAY_MS,
            max_bytes: 16 * 1024 * 1024,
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
        let base = self.retry_base_delay();
        let shift = (attempt.saturating_sub(1)).min(20);
        let delay = base.saturating_mul(1u64 << shift).min(MAX_RETRY_DELAY_MS);
        Duration::from_millis(delay)
    }
}

/// 网络层错误（TS 里是 `HttpStatusError` + 原生异常两类）。
#[derive(Debug, thiserror::Error)]
pub enum NetError {
    /// 非 2xx 响应；消息保持 `HTTP <status>` 口径，`status` 供调用方分类
    /// （TS `HttpStatusError`）。
    #[error("HTTP {0}")]
    HttpStatus(u16),
    /// 重定向目标不可接受（非 https / 主机不在白名单 / URL 非法）。
    #[error("redirect target rejected: {0}")]
    RedirectRejected(String),
    /// 响应体超过硬上限。
    #[error("response too large ({got} > {max})")]
    TooLarge {
        /// 实际（或声明）字节数。
        got: u64,
        /// 上限。
        max: u64,
    },
    /// 单次尝试超时。
    #[error("request timed out")]
    Timeout,
    /// 外部取消。
    #[error("aborted")]
    Aborted,
    /// 传输层错误（连接失败 / 断流 / TLS…）。
    #[error("transport error: {0}")]
    Transport(String),
    /// 响应体不是合法 JSON。
    #[error("invalid JSON body: {0}")]
    Json(String),
}

impl NetError {
    /// 状态码（仅 [`NetError::HttpStatus`]）。
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::HttpStatus(status) => Some(*status),
            _ => None,
        }
    }
}

/// 确定性失败不重试（TS `retryable`）：4xx（除 408 / 429）、外部取消、重定向目标被拒、体积超限。
#[must_use]
pub fn retryable(error: &NetError) -> bool {
    match error {
        // 重定向被拒 / 体积超限是配置或数据问题（NET-09）：重试只会得到同样的结果，
        // 流式读体超限时还会把最多 `max_bytes` 的正文再下载一遍
        NetError::Aborted | NetError::RedirectRejected(_) | NetError::TooLarge { .. } => false,
        NetError::HttpStatus(status) => {
            *status < 400 || *status >= 500 || RETRYABLE_CLIENT_STATUSES.contains(status)
        }
        NetError::Timeout | NetError::Transport(_) | NetError::Json(_) => true,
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
) -> Result<String, NetError> {
    let origin = Url::parse(from).map_err(|_| NetError::RedirectRejected("bad origin".into()))?;
    let target = origin
        .join(location)
        .map_err(|_| NetError::RedirectRejected("invalid redirect target".into()))?;
    let host = target.host_str().unwrap_or("").to_ascii_lowercase();
    let mut allowed: Vec<String> = vec![origin.host_str().unwrap_or("").to_ascii_lowercase()];
    allowed.extend(policy.redirect_hosts.iter().map(|h| h.to_ascii_lowercase()));
    if target.scheme() != "https"
        || !allowed.contains(&host)
        || !target.username().is_empty()
        || target.password().is_some()
    {
        return Err(NetError::RedirectRejected(host));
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
) -> Result<String, NetError> {
    let target = Url::parse(from)
        .ok()
        .and_then(|current| current.join(location).ok())
        .ok_or_else(|| NetError::RedirectRejected("invalid redirect target".into()))?;
    redirect_target(initial, target.as_str(), policy)
}

/* ───────────────────────── 代理设置（M4） ───────────────────────── */

/// 代理模式（TS `PROXY_MODES`）。
pub const PROXY_MODES: [&str; 3] = ["system", "direct", "manual"];

/// 本机地址永远绕过代理（OBS / 自建 http overlay）（TS `PROXY_BYPASS_RULES`）。
pub const PROXY_BYPASS_RULES: &str = "<local>;127.0.0.1;localhost;[::1]";

/// 手动代理地址清洗（TS `sanitizeProxyUrl`）。
///
/// 只接受 `http` / `https` / `socks4` / `socks5` 且带主机；端口可缺省。
/// **凭据不进代理规则**：Chromium 的 `proxyRules` 不接受 `user:pass`，
/// 写进去整条规则会被忽略。
#[must_use]
pub fn sanitize_proxy_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 512 {
        return String::new();
    }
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
    let Ok(url) = Url::parse(&with_scheme) else {
        return String::new();
    };
    let scheme = url.scheme().to_ascii_lowercase();
    if !["http", "https", "socks4", "socks5"].contains(&scheme.as_str()) {
        return String::new();
    }
    let Some(host) = url.host_str().filter(|h| !h.is_empty()) else {
        return String::new();
    };
    match url.port() {
        Some(port) => format!("{scheme}://{host}:{port}"),
        None => format!("{scheme}://{host}"),
    }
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
        assert!(!retryable(&NetError::HttpStatus(404)));
        assert!(!retryable(&NetError::HttpStatus(403)));
        assert!(retryable(&NetError::HttpStatus(408)));
        assert!(retryable(&NetError::HttpStatus(429)));
        assert!(retryable(&NetError::HttpStatus(500)));
        assert!(retryable(&NetError::HttpStatus(302)));
        assert!(retryable(&NetError::Timeout));
        assert!(retryable(&NetError::Transport("boom".into())));
        assert!(!retryable(&NetError::Aborted));
        // NET-09：配置 / 数据问题，重试结果不变
        assert!(!retryable(&NetError::RedirectRejected(
            "evil.example".into()
        )));
        assert!(!retryable(&NetError::TooLarge { got: 2, max: 1 }));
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
