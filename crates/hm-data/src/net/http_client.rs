//! 受限 fetch 的注入接口（`src/main/fetchSafe.ts` 的 Rust 侧收口）。
//!
//! > **跨包文件**：`hm_data::net` 模块归 W1-stores，本文件由 W1-cards-cloud 先落地。
//! > 若 W1-stores 已先合入同名文件，波次 2 合并时以先合入者为准。
//!
//! # TS → Rust 对应
//!
//! | TS（`src/main/fetchSafe.ts`） | Rust |
//! | --- | --- |
//! | `fetchBytesLimited(url, { maxBytes, timeoutMs, userAgent, maxAttempts, retryBaseDelayMs, headers, redirectHosts })` | [`HttpClient::fetch_bytes_limited`] + [`HttpRequest`] |
//! | `FetchPolicy.fetchFn`（测试注入） | 实现 [`HttpClient`] 的任意类型（[`StubHttpClient`] 即测试桩） |
//! | `HttpStatusError`（`HTTP <status>`） | [`HttpError::Status`]，`Display` 逐字保持 `HTTP <status>` |
//! | `HEARTHMATE_USER_AGENT` | [`HEARTHMATE_USER_AGENT`] |
//! | `readResponseBytesLimited` 的流式上限 | 实现方在读体阶段执行 [`HttpRequest::max_bytes`] |
//! | `redirect: 'manual'` + 同主机白名单 + 5 跳 | [`RedirectPolicy`] |
//! | `parseMaybeGzJson(buf, maxOutputLength)` | [`parse_maybe_gz_json`] |
//!
//! # 为什么是**阻塞**接口
//!
//! TS 侧全链路 `async`，但 Rust 侧把它做成阻塞 trait：
//!
//! 1. 对象安全（`dyn HttpClient`）。`async fn` in trait 不是对象安全的，改成
//!    `-> impl Future` 就没法用 `Arc<dyn HttpClient>` 注入，而卡库 / 云统计 / 卡图三处
//!    都要在运行期换实现（生产 reqwest、测试桩、离线回放空实现）。
//! 2. 数据层本来就在做同步文件 IO（卡库缓存、云信封、卡图落盘），再引入一套 async 文件 IO
//!    只会让同一个模块里两种执行模型并存。
//! 3. 调用方（hm-app）在 tokio 上用 `spawn_blocking` 包一层即可，与 TS 的「后台刷新」
//!    语义一致；这一点在各调用点的文档注释里写明。

use std::time::Duration;

/// 出站请求统一 UA 标识（`fetchSafe.ts` 的 `HEARTHMATE_USER_AGENT`，逐字节一致）。
pub const HEARTHMATE_USER_AGENT: &str = "Mozilla/5.0 HearthMate";

/// 最大重定向跳数（`fetchSafe.ts` 的 `MAX_REDIRECTS`）。
pub const MAX_REDIRECTS: u32 = 5;

/// 重定向策略（`fetchSafe.ts`：`redirect: 'manual'` + 同主机 https 白名单 + 5 跳）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RedirectPolicy {
    /// 允许跟随到的**额外**主机名（小写）。起始 URL 的主机永远允许。
    pub extra_hosts: Vec<String>,
    /// 最大跳数；`None` 用 [`MAX_REDIRECTS`]。
    pub max_hops: Option<u32>,
}

impl RedirectPolicy {
    /// 只允许同主机 https 重定向（TS 的缺省口径）。
    #[must_use]
    pub fn same_host() -> Self {
        Self::default()
    }

    /// 本次请求允许的最大跳数。
    #[must_use]
    pub fn hops(&self) -> u32 {
        self.max_hops.unwrap_or(MAX_REDIRECTS)
    }

    /// 目标主机是否放行（起始主机或白名单内；两侧都按小写比较）。
    #[must_use]
    pub fn allows_host(&self, origin_host: &str, target_host: &str) -> bool {
        let target = target_host.to_ascii_lowercase();
        if target == origin_host.to_ascii_lowercase() {
            return true;
        }
        self.extra_hosts
            .iter()
            .any(|h| h.to_ascii_lowercase() == target)
    }
}

/// 一次受限取数请求。
///
/// 字段与 `fetchSafe.ts` 的 `FetchPolicy & { maxBytes }` 一一对应；
/// TS 里缺省不限时 / 不重试的口径在这里用 `Option` / `1` 表达。
#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub url: String,
    /// 响应体硬上限（字节）。声明 `content-length` 超限即拒，流式阶段也要复核。
    pub max_bytes: u64,
    /// 单次尝试的超时；`None` 表示不限时（TS 的 `timeoutMs` 缺省）。
    pub timeout: Option<Duration>,
    /// 总尝试次数（1 = 不重试）；实现方按 TS 的 `sanitizeAttempts` 夹到 1..=10。
    pub max_attempts: u32,
    /// 重试指数退避基数；实现方按 TS 夹到 ≤30 s。
    pub retry_base_delay: Duration,
    pub user_agent: Option<String>,
    /// 额外请求头（与 `user_agent` 合并；显式头优先）。
    pub headers: Vec<(String, String)>,
    pub redirect: RedirectPolicy,
}

impl HttpRequest {
    /// TS 的「常规一发」：UA 已填、单次尝试、给定上限与超时。
    #[must_use]
    pub fn new(url: impl Into<String>, max_bytes: u64, timeout: Duration) -> Self {
        Self {
            url: url.into(),
            max_bytes,
            timeout: Some(timeout),
            max_attempts: 1,
            retry_base_delay: Duration::from_millis(500),
            user_agent: Some(HEARTHMATE_USER_AGENT.to_string()),
            headers: Vec::new(),
            redirect: RedirectPolicy::same_host(),
        }
    }

    /// 设置总尝试次数（TS 的 `maxAttempts`）。
    #[must_use]
    pub fn with_attempts(mut self, attempts: u32, base_delay: Duration) -> Self {
        self.max_attempts = attempts;
        self.retry_base_delay = base_delay;
        self
    }

    /// 追加一个请求头（TS 的 `headers`）。
    #[must_use]
    pub fn with_header(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.headers.push((name.into(), value.into()));
        self
    }
}

/// 取数失败。`Status` 的 `Display` 与 TS 的 `HttpStatusError` 逐字一致（`HTTP 404`），
/// 云统计的每端点状态分类（`http` / `network` / `invalid-payload`）依赖这个口径。
#[derive(Debug, thiserror::Error)]
pub enum HttpError {
    /// 非 2xx（含耗尽跳数的重定向）。
    #[error("HTTP {0}")]
    Status(u16),
    /// 声明或实际体积超过 `max_bytes`。消息前缀 `response too large` 与 TS 一致。
    #[error("response too large ({actual} > {limit})")]
    TooLarge { actual: u64, limit: u64 },
    /// 重定向目标被拒（非 https 或不在白名单）。
    #[error("redirect target rejected: {0}")]
    RedirectRejected(String),
    /// 超时。
    #[error("request timed out")]
    Timeout,
    /// 传输层错误（DNS / 连接 / 断流…）。
    #[error("network error: {0}")]
    Network(String),
}

/// 受限取数。全部实现都必须遵守 `max_bytes` 与 `redirect` 口径。
///
/// 阻塞调用：见模块头「为什么是阻塞接口」。
pub trait HttpClient: Send + Sync + std::fmt::Debug {
    /// 取原始字节（TS 的 `fetchBytesLimited`）。
    ///
    /// # Errors
    /// 见 [`HttpError`]。重试已在实现内部按 `max_attempts` 完成，返回的是最后一次失败。
    fn fetch_bytes_limited(&self, req: &HttpRequest) -> Result<Vec<u8>, HttpError>;

    /// 取 JSON（TS 的 `fetchJsonLimited`）。默认实现 = 取字节 + `serde_json` 解析。
    ///
    /// # Errors
    /// 传输失败同 [`HttpClient::fetch_bytes_limited`]；解析失败归到
    /// [`HttpError::Network`] 之外的确定性失败由调用方判断，这里统一折成
    /// [`HttpError::Network`] 并带上解析错误文本（TS 侧 `JSON.parse` 抛的也是普通 Error）。
    fn fetch_json_limited(&self, req: &HttpRequest) -> Result<serde_json::Value, HttpError> {
        let bytes = self.fetch_bytes_limited(req)?;
        serde_json::from_slice(&bytes).map_err(|e| HttpError::Network(e.to_string()))
    }
}

/// `.gz.json` 端点正文解码（`fetchSafe.ts` 的 `parseMaybeGzJson`，D-35）。
///
/// 先按明文解析（部分 CDN 已在传输层解压），失败再 gunzip。`max_output` 对应
/// TS 的 `maxOutputLength`：解压产物超限即失败，不把 64 MB 的炸弹读进内存。
///
/// # Errors
/// 明文与 gunzip 两条路都解析不出 JSON 时返回错误文本。
pub fn parse_maybe_gz_json(buf: &[u8], max_output: u64) -> Result<serde_json::Value, String> {
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(buf) {
        return Ok(value);
    }
    let plain = gunzip_limited(buf, max_output)?;
    serde_json::from_slice(&plain).map_err(|e| e.to_string())
}

/// 带产物上限的 gunzip（`zlib.gunzip({ maxOutputLength })`）。
///
/// # Errors
/// 解压失败或产物超过 `max_output` 时返回错误文本。
pub fn gunzip_limited(buf: &[u8], max_output: u64) -> Result<Vec<u8>, String> {
    use std::io::Read as _;
    let mut out = Vec::new();
    // `take(max+1)`：多读一个字节就能判定「超限」而不是「刚好等于上限」。
    let mut reader = flate2::read::GzDecoder::new(buf).take(max_output.saturating_add(1));
    reader
        .read_to_end(&mut out)
        .map_err(|e| format!("gunzip failed: {e}"))?;
    if out.len() as u64 > max_output {
        return Err(format!("gunzip output too large (> {max_output})"));
    }
    Ok(out)
}

/// 测试桩：按 URL 查表返回字节；未登记的 URL 返回 [`HttpError::Status`]`(404)`。
///
/// 对应 TS 测试里注入的 `fetchFn`。金标与单测**必须离线可跑**，所有网络路径都走它。
#[derive(Debug, Default)]
pub struct StubHttpClient {
    routes: std::sync::Mutex<indexmap::IndexMap<String, Result<Vec<u8>, u16>>>,
    /// 逐 URL 的调用次数，供「单飞 / 不重复打网」类断言。
    calls: std::sync::Mutex<indexmap::IndexMap<String, usize>>,
}

impl StubHttpClient {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一条成功路由。
    pub fn route_bytes(&self, url: impl Into<String>, body: impl Into<Vec<u8>>) {
        if let Ok(mut routes) = self.routes.lock() {
            routes.insert(url.into(), Ok(body.into()));
        }
    }

    /// 登记一条成功路由（JSON 文本）。
    pub fn route_json(&self, url: impl Into<String>, json: &serde_json::Value) {
        self.route_bytes(url, json.to_string().into_bytes());
    }

    /// 登记一条 HTTP 失败路由。
    pub fn route_status(&self, url: impl Into<String>, status: u16) {
        if let Ok(mut routes) = self.routes.lock() {
            routes.insert(url.into(), Err(status));
        }
    }

    /// 某 URL 被请求过几次。
    #[must_use]
    pub fn call_count(&self, url: &str) -> usize {
        self.calls
            .lock()
            .ok()
            .and_then(|c| c.get(url).copied())
            .unwrap_or(0)
    }
}

impl HttpClient for StubHttpClient {
    fn fetch_bytes_limited(&self, req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
        if let Ok(mut calls) = self.calls.lock() {
            *calls.entry(req.url.clone()).or_insert(0) += 1;
        }
        let hit = self
            .routes
            .lock()
            .ok()
            .and_then(|routes| routes.get(&req.url).cloned());
        match hit {
            Some(Ok(body)) => {
                if body.len() as u64 > req.max_bytes {
                    return Err(HttpError::TooLarge {
                        actual: body.len() as u64,
                        limit: req.max_bytes,
                    });
                }
                Ok(body)
            }
            Some(Err(status)) => Err(HttpError::Status(status)),
            None => Err(HttpError::Status(404)),
        }
    }
}

/// 永远失败的实现：离线回放工具与「云统计关闭」路径用，保证不会真的出网。
#[derive(Debug, Default, Clone, Copy)]
pub struct OfflineHttpClient;

impl HttpClient for OfflineHttpClient {
    fn fetch_bytes_limited(&self, _req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
        Err(HttpError::Network("offline".into()))
    }
}

#[cfg(feature = "reqwest-client")]
pub use reqwest_client::ReqwestHttpClient;

#[cfg(feature = "reqwest-client")]
mod reqwest_client {
    //! 生产实现：`reqwest`（rustls）。逐条复现 `fetchSafe.ts` 的策略。
    //!
    //! 代理：reqwest 默认读系统环境变量（`HTTP_PROXY` / `HTTPS_PROXY` / `NO_PROXY`），
    //! 对应 TS 侧 Electron `net.fetch` 走系统代理的口径；手动代理由 hm-app 构造时注入。

    use super::{HttpClient, HttpError, HttpRequest, MAX_REDIRECTS};

    /// `reqwest` 阻塞客户端。构造一次全进程复用（连接池）。
    #[derive(Debug)]
    pub struct ReqwestHttpClient {
        inner: reqwest::blocking::Client,
    }

    impl ReqwestHttpClient {
        /// 建一个不自动跟随重定向的客户端（跳数与目标校验由本模块自己做，
        /// 对应 TS 的 `redirect: 'manual'`）。
        ///
        /// # Errors
        /// TLS / 连接池初始化失败。
        pub fn new() -> Result<Self, HttpError> {
            let inner = reqwest::blocking::Client::builder()
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .map_err(|e| HttpError::Network(e.to_string()))?;
            Ok(Self { inner })
        }

        /// 用现成的 client（hm-app 注入代理配置时用）。
        #[must_use]
        pub fn with_client(inner: reqwest::blocking::Client) -> Self {
            Self { inner }
        }

        fn attempt(&self, req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
            use std::io::Read as _;
            let mut current = req.url.clone();
            for _ in 0..=req.redirect.hops().min(MAX_REDIRECTS) {
                let origin = url_host(&current)?;
                let mut builder = self.inner.get(&current);
                if let Some(t) = req.timeout {
                    builder = builder.timeout(t);
                }
                if let Some(ua) = &req.user_agent {
                    builder = builder.header(reqwest::header::USER_AGENT, ua);
                }
                for (name, value) in &req.headers {
                    builder = builder.header(name.as_str(), value.as_str());
                }
                let res = builder.send().map_err(map_reqwest_err)?;
                let status = res.status();
                if status.is_redirection() {
                    let location = res
                        .headers()
                        .get(reqwest::header::LOCATION)
                        .and_then(|v| v.to_str().ok())
                        .map(str::to_owned)
                        .ok_or(HttpError::Status(status.as_u16()))?;
                    let target = resolve_redirect(&current, &location)?;
                    let target_host = url_host(&target)?;
                    if !target.starts_with("https://")
                        || !req.redirect.allows_host(&origin, &target_host)
                    {
                        return Err(HttpError::RedirectRejected(target_host));
                    }
                    current = target;
                    continue;
                }
                if !status.is_success() {
                    return Err(HttpError::Status(status.as_u16()));
                }
                // 声明长度先判（TS：`content-length > maxBytes` 直接拒）
                if let Some(declared) = res.content_length() {
                    if declared > req.max_bytes {
                        return Err(HttpError::TooLarge {
                            actual: declared,
                            limit: req.max_bytes,
                        });
                    }
                }
                let mut out = Vec::new();
                let mut reader = res.take(req.max_bytes.saturating_add(1));
                reader
                    .read_to_end(&mut out)
                    .map_err(|e| HttpError::Network(e.to_string()))?;
                if out.len() as u64 > req.max_bytes {
                    return Err(HttpError::TooLarge {
                        actual: out.len() as u64,
                        limit: req.max_bytes,
                    });
                }
                return Ok(out);
            }
            Err(HttpError::Status(310))
        }
    }

    /// 4xx（除 408/429）不重试，与 TS 的 `retryable` 同口径。
    fn retryable(err: &HttpError) -> bool {
        match err {
            HttpError::Status(s) => *s < 400 || *s >= 500 || *s == 408 || *s == 429,
            HttpError::TooLarge { .. } | HttpError::RedirectRejected(_) => false,
            _ => true,
        }
    }

    fn map_reqwest_err(e: reqwest::Error) -> HttpError {
        if e.is_timeout() {
            HttpError::Timeout
        } else {
            HttpError::Network(e.to_string())
        }
    }

    fn url_host(url: &str) -> Result<String, HttpError> {
        let rest = url
            .split_once("://")
            .map(|(_, rest)| rest)
            .ok_or_else(|| HttpError::Network(format!("invalid url: {url}")))?;
        let host = rest
            .split(['/', '?', '#'])
            .next()
            .unwrap_or_default()
            .split('@')
            .next_back()
            .unwrap_or_default();
        Ok(host
            .split(':')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase())
    }

    /// 只处理绝对与根相对两种 Location（上游实际只会给这两种）。
    fn resolve_redirect(from: &str, location: &str) -> Result<String, HttpError> {
        if location.contains("://") {
            return Ok(location.to_string());
        }
        let (scheme, rest) = from
            .split_once("://")
            .ok_or_else(|| HttpError::Network(format!("invalid url: {from}")))?;
        let host = rest.split('/').next().unwrap_or_default();
        if let Some(path) = location.strip_prefix('/') {
            Ok(format!("{scheme}://{host}/{path}"))
        } else {
            Err(HttpError::RedirectRejected(location.to_string()))
        }
    }

    impl HttpClient for ReqwestHttpClient {
        fn fetch_bytes_limited(&self, req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
            let attempts = req.max_attempts.clamp(1, 10);
            let base = req.retry_base_delay.min(std::time::Duration::from_secs(30));
            let mut last = HttpError::Network("no attempt".into());
            for attempt in 1..=attempts {
                match self.attempt(req) {
                    Ok(bytes) => return Ok(bytes),
                    Err(e) => {
                        let again = attempt < attempts && retryable(&e);
                        last = e;
                        if !again {
                            break;
                        }
                        let delay = base
                            .saturating_mul(1u32 << (attempt - 1).min(16))
                            .min(std::time::Duration::from_secs(30));
                        std::thread::sleep(delay);
                    }
                }
            }
            Err(last)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redirect_policy_allows_same_host_case_insensitively() {
        let policy = RedirectPolicy::same_host();
        assert!(policy.allows_host("api.example.com", "API.Example.com"));
        assert!(!policy.allows_host("api.example.com", "evil.example.com"));
    }

    #[test]
    fn redirect_policy_allows_listed_extra_hosts() {
        let policy = RedirectPolicy {
            extra_hosts: vec!["cdn.example.com".into()],
            max_hops: Some(2),
        };
        assert!(policy.allows_host("api.example.com", "cdn.example.com"));
        assert_eq!(policy.hops(), 2);
        assert_eq!(RedirectPolicy::same_host().hops(), MAX_REDIRECTS);
    }

    #[test]
    fn http_status_error_message_matches_ts() {
        assert_eq!(HttpError::Status(404).to_string(), "HTTP 404");
    }

    #[test]
    fn stub_client_enforces_max_bytes_and_counts_calls() {
        let stub = StubHttpClient::new();
        stub.route_bytes("https://x/a", vec![1, 2, 3, 4]);
        let req = HttpRequest::new("https://x/a", 2, Duration::from_secs(1));
        assert!(matches!(
            stub.fetch_bytes_limited(&req),
            Err(HttpError::TooLarge { .. })
        ));
        assert_eq!(stub.call_count("https://x/a"), 1);
    }

    #[test]
    fn stub_client_unrouted_url_is_404() {
        let stub = StubHttpClient::new();
        let req = HttpRequest::new("https://x/none", 16, Duration::from_secs(1));
        assert!(matches!(
            stub.fetch_bytes_limited(&req),
            Err(HttpError::Status(404))
        ));
    }

    #[test]
    fn parse_maybe_gz_json_accepts_plain_and_gzipped() {
        let plain = br#"{"a":1}"#;
        assert_eq!(
            parse_maybe_gz_json(plain, 1024).expect("plain"),
            serde_json::json!({ "a": 1 })
        );
        let gz = {
            use std::io::Write as _;
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(plain).expect("write");
            enc.finish().expect("finish")
        };
        assert_eq!(
            parse_maybe_gz_json(&gz, 1024).expect("gz"),
            serde_json::json!({ "a": 1 })
        );
    }

    #[test]
    fn gunzip_limited_rejects_oversized_output() {
        let gz = {
            use std::io::Write as _;
            let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            enc.write_all(&vec![b'x'; 4096]).expect("write");
            enc.finish().expect("finish")
        };
        assert!(gunzip_limited(&gz, 16).is_err());
        assert_eq!(gunzip_limited(&gz, 8192).expect("ok").len(), 4096);
    }

    #[test]
    fn offline_client_never_succeeds() {
        let req = HttpRequest::new("https://x/a", 16, Duration::from_secs(1));
        assert!(OfflineHttpClient.fetch_bytes_limited(&req).is_err());
    }
}
