//! 受限 fetch 的注入接口（`archive/electron-ts:src/main/fetchSafe.ts` 的 Rust 侧收口）。
//!
//! > **分工（集成时定案）**：策略判据全在 [`crate::net::policy`]（纯函数），
//! > 本文件只管注入面与传输。`reqwest-client` 特性提供的 `ReqwestHttpClient` 每次请求先把 [`HttpRequest`]
//! > 投影成 [`FetchPolicy`]（[`HttpRequest::fetch_policy`]），头部合并、重定向判定与
//! > 目标校验、重试判据、退避时长、尝试次数上限逐项调 `policy` 的函数，
//! > 传输层不保留第二份同名逻辑。
//!
//! # TS → Rust 对应
//!
//! | TS（`archive/electron-ts:src/main/fetchSafe.ts`） | Rust |
//! | --- | --- |
//! | `fetchBytesLimited(url, { maxBytes, timeoutMs, userAgent, maxAttempts, retryBaseDelayMs, headers, redirectHosts })` | [`HttpClient::fetch_bytes_limited`] + [`HttpRequest`] |
//! | `FetchPolicy.fetchFn`（测试注入） | 实现 [`HttpClient`] 的任意类型（`StubHttpClient` 即测试桩，`test-support` 打开） |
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

use crate::net::policy::{FetchPolicy, DEFAULT_RETRY_BASE_DELAY_MS};

/// 取数失败。转自 [`crate::net::policy`]：重试判据按它的变体分类，类型只有一份。
pub use crate::net::policy::HttpError;

/// 出站请求统一 UA 标识（`fetchSafe.ts` 的 `HEARTHMATE_USER_AGENT`，逐字节一致）。
///
/// 转自 [`crate::net::policy`]：常量只有一份。
pub use crate::net::policy::HEARTHMATE_USER_AGENT;

/// 最大重定向跳数（`fetchSafe.ts` 的 `MAX_REDIRECTS`）。转自 [`crate::net::policy`]。
pub use crate::net::policy::MAX_REDIRECTS;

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
}

/// 请求方法。绝大多数数据源是 GET；国服官网卡牌浏览器的检索接口只收 POST JSON（F1-08 / WP-4F）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HttpMethod {
    #[default]
    Get,
    /// 带 [`HttpRequest::body`] 的 POST。**不跟随重定向**（3xx 直接按状态码失败）：
    /// 跟过去就得决定要不要把请求体再发给另一个地址，这里一律不发。
    Post,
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
    /// 请求方法（缺省 GET；F1-08 / WP-4F 起才有 POST）。
    pub method: HttpMethod,
    /// 请求体（仅 [`HttpMethod::Post`]）。
    pub body: Option<Vec<u8>>,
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
            retry_base_delay: Duration::from_millis(DEFAULT_RETRY_BASE_DELAY_MS),
            user_agent: Some(HEARTHMATE_USER_AGENT.to_string()),
            headers: Vec::new(),
            redirect: RedirectPolicy::same_host(),
            method: HttpMethod::Get,
            body: None,
        }
    }

    /// POST 一段 JSON（单次尝试；`Content-Type: application/json`）。
    ///
    /// 只用于公开数据接口（国服官网卡库检索），请求体由调用方构造——**不得**带账号、
    /// 设备或对局信息。
    #[must_use]
    pub fn post_json(
        url: impl Into<String>,
        max_bytes: u64,
        timeout: Duration,
        body: &serde_json::Value,
    ) -> Self {
        let mut req =
            Self::new(url, max_bytes, timeout).with_header("Content-Type", "application/json");
        req.method = HttpMethod::Post;
        req.body = Some(body.to_string().into_bytes());
        req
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

    /// 投影成 [`FetchPolicy`]：头部合并、尝试次数、退避与重定向白名单的判据面。
    ///
    /// [`HttpRequest`] 是注入面（调用方填什么），[`FetchPolicy`] 只取 `policy` 判据要读的字段，
    /// 这里只做形态转换，不带任何策略决定；超时与体积上限由传输层直接读本结构。
    #[must_use]
    pub fn fetch_policy(&self) -> FetchPolicy {
        FetchPolicy {
            redirect_hosts: self.redirect.extra_hosts.clone(),
            user_agent: self.user_agent.clone(),
            headers: self.headers.clone(),
            max_attempts: self.max_attempts,
            // `Duration` → 毫秒：`policy` 的夹紧（≤30 s）在 `retry_base_delay()` 里做。
            retry_base_delay_ms: u64::try_from(self.retry_base_delay.as_millis())
                .unwrap_or(u64::MAX),
        }
    }
}

/// 受限取数。全部实现都必须遵守 `max_bytes` 与 `redirect` 口径。
///
/// 阻塞调用：见模块头「为什么是阻塞接口」。
///
/// 只有 [`HttpClient::fetch_response_limited_with_progress`] 必须实现，其余方法都默认转调它：包一层的实现
/// 只覆盖这一个，条件请求的 304 与 validator、读体进度就都原样传下去。
pub trait HttpClient: Send + Sync + std::fmt::Debug {
    /// 取数并报告读体进度；条件请求的 304 连同 validator 原样返回，不当失败。
    ///
    /// # Errors
    /// 见 [`HttpError`]。重试已在实现内部按 `max_attempts` 完成，返回的是最后一次失败。
    fn fetch_response_limited_with_progress(
        &self,
        req: &HttpRequest,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<HttpResponse, HttpError>;

    /// 取原始字节并报告读体进度；304 等非 2xx 一律按 [`HttpError::Status`] 失败。
    ///
    /// # Errors
    /// 同 [`HttpClient::fetch_response_limited_with_progress`]，另加非 2xx 状态。
    fn fetch_bytes_limited_with_progress(
        &self,
        req: &HttpRequest,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, HttpError> {
        self.fetch_response_limited_with_progress(req, progress)
            .and_then(HttpResponse::into_bytes)
    }

    /// 取原始字节（TS 的 `fetchBytesLimited`）。
    ///
    /// # Errors
    /// 同 [`HttpClient::fetch_bytes_limited_with_progress`]。
    fn fetch_bytes_limited(&self, req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
        self.fetch_bytes_limited_with_progress(req, &mut |_, _| {})
    }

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

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

impl HttpResponse {
    pub fn ok(body: Vec<u8>) -> Self {
        Self {
            status: 200,
            body,
            etag: None,
            last_modified: None,
        }
    }

    fn into_bytes(self) -> Result<Vec<u8>, HttpError> {
        if (200..300).contains(&self.status) {
            Ok(self.body)
        } else {
            Err(HttpError::Status(self.status))
        }
    }
}

/// gunzip 失败（[`gunzip_limited`]）。
#[derive(Debug, thiserror::Error)]
pub enum GunzipError {
    #[error("gunzip failed: {0}")]
    Io(#[from] std::io::Error),
    /// 解压产物超过上限（防 gzip 炸弹）
    #[error("gunzip output too large (> {limit})")]
    TooLarge { limit: u64 },
}

/// `.gz.json` 正文解不出 JSON（[`parse_maybe_gz_json`]）。
#[derive(Debug, thiserror::Error)]
pub enum GzJsonError {
    #[error(transparent)]
    Gunzip(#[from] GunzipError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

/// `.gz.json` 端点正文解码（`fetchSafe.ts` 的 `parseMaybeGzJson`，D-35）。
///
/// 先按明文解析（部分 CDN 已在传输层解压），失败再 gunzip。`max_output` 对应
/// TS 的 `maxOutputLength`：解压产物超限即失败，不把 64 MB 的炸弹读进内存。
///
/// # Errors
/// 明文与 gunzip 两条路都解析不出 JSON。
pub fn parse_maybe_gz_json(buf: &[u8], max_output: u64) -> Result<serde_json::Value, GzJsonError> {
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(buf) {
        return Ok(value);
    }
    let plain = gunzip_limited(buf, max_output)?;
    Ok(serde_json::from_slice(&plain)?)
}

/// 带产物上限的 gunzip（`zlib.gunzip({ maxOutputLength })`）。
///
/// # Errors
/// 解压失败或产物超过 `max_output`。
pub fn gunzip_limited(buf: &[u8], max_output: u64) -> Result<Vec<u8>, GunzipError> {
    use std::io::Read as _;
    let mut out = Vec::new();
    // `take(max+1)`：多读一个字节就能判定「超限」而不是「刚好等于上限」。
    let mut reader = flate2::read::GzDecoder::new(buf).take(max_output.saturating_add(1));
    reader.read_to_end(&mut out)?;
    if out.len() as u64 > max_output {
        return Err(GunzipError::TooLarge { limit: max_output });
    }
    Ok(out)
}

/// 测试桩：按 URL 查表返回字节；未登记的 URL 返回 [`HttpError::Status`]`(404)`。
///
/// 对应 TS 测试里注入的 `fetchFn`。金标与单测**必须离线可跑**，所有网络路径都走它。
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default)]
pub struct StubHttpClient {
    routes: std::sync::Mutex<indexmap::IndexMap<String, Result<HttpResponse, u16>>>,
    /// 逐 URL 的调用次数，供「单飞 / 不重复打网」类断言。
    calls: std::sync::Mutex<indexmap::IndexMap<String, usize>>,
    /// 逐 URL 的最近一次请求（看方法、请求体、被改写后的超时，F1-08 / WP-4F）。
    last: std::sync::Mutex<indexmap::IndexMap<String, HttpRequest>>,
}

#[cfg(any(test, feature = "test-support"))]
impl StubHttpClient {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一条成功路由。
    pub fn route_bytes(&self, url: impl Into<String>, body: impl Into<Vec<u8>>) {
        self.route_response(url, HttpResponse::ok(body.into()));
    }

    pub fn route_response(&self, url: impl Into<String>, response: HttpResponse) {
        if let Ok(mut routes) = self.routes.lock() {
            routes.insert(url.into(), Ok(response));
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

    /// 某 URL 最近一次收到的请求。
    #[must_use]
    pub fn last_request(&self, url: &str) -> Option<HttpRequest> {
        self.last.lock().ok().and_then(|m| m.get(url).cloned())
    }
}

#[cfg(any(test, feature = "test-support"))]
impl HttpClient for StubHttpClient {
    fn fetch_response_limited_with_progress(
        &self,
        req: &HttpRequest,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<HttpResponse, HttpError> {
        if let Ok(mut calls) = self.calls.lock() {
            *calls.entry(req.url.clone()).or_insert(0) += 1;
        }
        if let Ok(mut last) = self.last.lock() {
            last.insert(req.url.clone(), req.clone());
        }
        let hit = self
            .routes
            .lock()
            .ok()
            .and_then(|routes| routes.get(&req.url).cloned());
        match hit {
            Some(Ok(response)) => {
                if response.body.len() as u64 > req.max_bytes {
                    return Err(HttpError::TooLarge {
                        actual: response.body.len() as u64,
                        limit: req.max_bytes,
                    });
                }
                progress(response.body.len() as u64, Some(response.body.len() as u64));
                Ok(response)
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
    fn fetch_response_limited_with_progress(
        &self,
        _req: &HttpRequest,
        _progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Network("offline".into()))
    }
}

#[cfg(feature = "reqwest-client")]
pub use reqwest_client::ReqwestHttpClient;

#[cfg(feature = "reqwest-client")]
mod reqwest_client {
    //! 生产实现：`reqwest`（rustls）。**策略全部来自 [`crate::net::policy`]**，
    //! 本模块只负责发请求、读体、计跳数。
    //!
    //! | 该做的判断 | 调用的纯函数 |
    //! | --- | --- |
    //! | 请求头合并（UA + 显式头） | [`FetchPolicy::merged_headers`] |
    //! | 这是不是重定向 | [`policy::is_redirect_status`] |
    //! | 能不能跟这一跳 | [`policy::redirect_target_from_origin`]（https；初始主机 + 显式白名单；相对地址按当前 URL 解析；拒绝 userinfo） |
    //! | 还要不要重试 | [`policy::retryable`] |
    //! | 等多久再来 | [`FetchPolicy::backoff`] |
    //! | 总共试几次 | [`FetchPolicy::attempts`] |
    //!
    //! 代理：[`ReqwestHttpClient::new`] 用 reqwest 默认（环境变量 `HTTP_PROXY` / `HTTPS_PROXY` / `NO_PROXY`，
    //! Windows 另读注册表固定代理）。生产客户端由 hm-app 按 [`policy::resolve_proxy_config`] 的结果构造后经
    //! [`ReqwestHttpClient::with_client`] 注入：手动代理 / 直连，以及 Windows「跟随系统」时按 WinHTTP 解析
    //! PAC / WPAD 的逐地址代理回调（IR2-D-02，纯逻辑见 [`crate::net::system_proxy`]）。

    use super::{HttpClient, HttpError, HttpMethod, HttpRequest, HttpResponse, MAX_REDIRECTS};
    use crate::net::policy::{self, FetchPolicy};
    use std::time::Duration;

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

        fn attempt(
            &self,
            req: &HttpRequest,
            policy: &FetchPolicy,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<HttpResponse, HttpError> {
            let started = std::time::Instant::now();
            follow_redirects(
                req,
                policy,
                &mut || started.elapsed(),
                &mut |url, timeout| self.send_once(req, policy, url, timeout, &mut *progress),
            )
        }

        /// 发一跳：重定向状态回 Location（缺 Location 按原状态码失败），否则读完正文。
        fn send_once(
            &self,
            req: &HttpRequest,
            policy: &FetchPolicy,
            url: &str,
            timeout: Option<Duration>,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<Hop, HttpError> {
            use std::io::Read as _;
            let mut builder = match req.method {
                HttpMethod::Get => self.inner.get(url),
                HttpMethod::Post => self.inner.post(url),
            };
            if let Some(t) = timeout {
                builder = builder.timeout(t);
            }
            for (name, value) in policy.merged_headers() {
                builder = builder.header(name.as_str(), value.as_str());
            }
            if let Some(body) = &req.body {
                builder = builder.body(body.clone());
            }
            let res = builder.send().map_err(map_reqwest_err)?;
            let status = res.status().as_u16();
            if policy::is_redirect_status(status) {
                let location = res
                    .headers()
                    .get(reqwest::header::LOCATION)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned)
                    .ok_or(HttpError::Status(status))?;
                return Ok(Hop::Redirect { status, location });
            }
            let etag = res
                .headers()
                .get(reqwest::header::ETAG)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let last_modified = res
                .headers()
                .get(reqwest::header::LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            if status == 304 && req.method == HttpMethod::Get {
                return Ok(Hop::Done(HttpResponse {
                    status,
                    body: Vec::new(),
                    etag,
                    last_modified,
                }));
            }
            if !(200..300).contains(&status) {
                return Err(HttpError::Status(status));
            }
            // 声明长度先判（TS：`content-length > maxBytes` 直接拒）
            let declared = res.content_length();
            if let Some(declared) = declared {
                if declared > req.max_bytes {
                    return Err(HttpError::TooLarge {
                        actual: declared,
                        limit: req.max_bytes,
                    });
                }
            }
            progress(0, declared);
            let mut out = Vec::new();
            let mut reader = res.take(req.max_bytes.saturating_add(1));
            let mut chunk = [0_u8; 64 * 1024];
            loop {
                let n = reader.read(&mut chunk).map_err(map_body_err)?;
                if n == 0 {
                    break;
                }
                out.extend_from_slice(&chunk[..n]);
                progress(out.len() as u64, declared);
            }
            if out.len() as u64 > req.max_bytes {
                return Err(HttpError::TooLarge {
                    actual: out.len() as u64,
                    limit: req.max_bytes,
                });
            }
            Ok(Hop::Done(HttpResponse {
                status,
                body: out,
                etag,
                last_modified,
            }))
        }
    }

    /// 一跳的结果。
    enum Hop {
        /// 重定向状态码与原样的 Location（可能是相对地址）。
        Redirect { status: u16, location: String },
        /// 终点响应（正文已读完）。
        Done(HttpResponse),
    }

    /// 发一跳：这一跳的 URL 与剩余超时 → 重定向或终点响应。
    type SendHop<'a> = dyn FnMut(&str, Option<Duration>) -> Result<Hop, HttpError> + 'a;

    /// 一次尝试里跟随重定向：所有跳共享 `req.timeout` 的预算，`elapsed` 报这次尝试已用的时长（生产是
    /// `Instant`，测试注入假时钟）；每跳的目标交给 policy 校验，跳数用完报 310。
    fn follow_redirects(
        req: &HttpRequest,
        policy: &FetchPolicy,
        elapsed: &mut dyn FnMut() -> Duration,
        send: &mut SendHop<'_>,
    ) -> Result<HttpResponse, HttpError> {
        let mut current = req.url.clone();
        for _ in 0..=req.redirect.hops().min(MAX_REDIRECTS) {
            let timeout = attempt_timeout(req.timeout, elapsed())?;
            match send(&current, timeout)? {
                Hop::Done(response) => return Ok(response),
                // POST 不跟随重定向（见 `HttpMethod::Post`）
                Hop::Redirect { status, .. } if req.method == HttpMethod::Post => {
                    return Err(HttpError::Status(status));
                }
                Hop::Redirect { location, .. } => {
                    // https + 初始主机/白名单 + 相对地址按当前 URL 解析，一律交给 policy。
                    current =
                        policy::redirect_target_from_origin(&req.url, &current, &location, policy)?;
                }
            }
        }
        // 跳数耗尽：TS 按最后一次的重定向状态码报错，这里统一用 310（Too many redirects）。
        Err(HttpError::Status(310))
    }

    /// 一次尝试的所有重定向共享预算，重试从新的 Instant 开始。
    fn attempt_timeout(
        timeout: Option<Duration>,
        elapsed: Duration,
    ) -> Result<Option<Duration>, HttpError> {
        timeout
            .map(|total| {
                total
                    .checked_sub(elapsed)
                    .filter(|left| !left.is_zero())
                    .ok_or(HttpError::Timeout)
            })
            .transpose()
    }

    fn map_body_err(error: std::io::Error) -> HttpError {
        if error.kind() == std::io::ErrorKind::TimedOut
            || error
                .get_ref()
                .and_then(|e| e.downcast_ref::<reqwest::Error>())
                .is_some_and(reqwest::Error::is_timeout)
        {
            HttpError::Timeout
        } else {
            HttpError::Network(error.to_string())
        }
    }

    fn map_reqwest_err(e: reqwest::Error) -> HttpError {
        // 建连阶段（含代理隧道 / TLS 握手）失败——包括客户端 `connect_timeout` 到点——一律算「连不上」
        // （真机验收 H-2：代理指向死端口时短因应是「网络不可达」，不是「请求超时」）
        if e.is_timeout() && !e.is_connect() {
            HttpError::Timeout
        } else {
            HttpError::Network(e.to_string())
        }
    }

    impl HttpClient for ReqwestHttpClient {
        fn fetch_response_limited_with_progress(
            &self,
            req: &HttpRequest,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<HttpResponse, HttpError> {
            let policy = req.fetch_policy();
            let attempts = policy.attempts();
            let mut last = HttpError::Network("no attempt".into());
            for attempt in 1..=attempts {
                match self.attempt(req, &policy, progress) {
                    Ok(bytes) => return Ok(bytes),
                    Err(e) => {
                        let again = attempt < attempts && policy::retryable(&e);
                        last = e;
                        if !again {
                            break;
                        }
                        std::thread::sleep(policy.backoff(attempt));
                    }
                }
            }
            Err(last)
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn redirects_consume_one_attempt_budget() {
            let total = Some(Duration::from_secs(10));
            assert_eq!(
                attempt_timeout(total, Duration::from_secs(3)).unwrap(),
                Some(Duration::from_secs(7))
            );
            assert_eq!(
                attempt_timeout(total, Duration::from_secs(8)).unwrap(),
                Some(Duration::from_secs(2))
            );
            for elapsed in [10, 11] {
                assert!(matches!(
                    attempt_timeout(total, Duration::from_secs(elapsed)),
                    Err(HttpError::Timeout)
                ));
            }
            assert_eq!(attempt_timeout(None, Duration::MAX).unwrap(), None);
        }

        /// 假时钟：每读一次往前走 `step`。
        fn ticking(step: Duration) -> impl FnMut() -> Duration {
            let mut now = Duration::ZERO;
            move || {
                let at = now;
                now += step;
                at
            }
        }

        /// R02：多跳共享一次尝试的超时预算——每跳拿到剩余时长；相对 Location 按当前 URL 解析。
        #[test]
        fn redirect_hops_share_one_timeout_budget() {
            let req = HttpRequest::new("https://a.example/start", 16, Duration::from_secs(10));
            let policy = req.fetch_policy();
            let mut seen = Vec::new();
            let result = follow_redirects(
                &req,
                &policy,
                &mut ticking(Duration::from_secs(3)),
                &mut |url, timeout| {
                    seen.push((url.to_owned(), timeout));
                    Ok(match seen.len() {
                        1 => Hop::Redirect {
                            status: 302,
                            location: "/second".into(),
                        },
                        2 => Hop::Redirect {
                            status: 301,
                            location: "third".into(),
                        },
                        _ => Hop::Done(HttpResponse::ok(b"ok".to_vec())),
                    })
                },
            );
            assert_eq!(result.unwrap().body, b"ok");
            let secs = |n| Some(Duration::from_secs(n));
            assert_eq!(
                seen,
                [
                    ("https://a.example/start".to_owned(), secs(10)),
                    ("https://a.example/second".to_owned(), secs(7)),
                    ("https://a.example/third".to_owned(), secs(4)),
                ]
            );
        }

        /// R02：预算在跳转途中用完即超时，不再发下一跳。
        #[test]
        fn redirect_chain_times_out_when_the_budget_runs_out() {
            let req = HttpRequest::new("https://a.example/", 16, Duration::from_secs(10));
            let policy = req.fetch_policy();
            let mut sent = 0;
            let result = follow_redirects(
                &req,
                &policy,
                &mut ticking(Duration::from_secs(6)),
                &mut |_, _| {
                    sent += 1;
                    Ok(Hop::Redirect {
                        status: 302,
                        location: "/again".into(),
                    })
                },
            );
            assert!(matches!(result, Err(HttpError::Timeout)), "{result:?}");
            assert_eq!(sent, 2);
        }

        /// 白名单基准始终是初始主机：跳到白名单 CDN 后，CDN 再跳去第三方主机仍被拒；
        /// 跳数用完报 310；POST 不跟随。
        #[test]
        fn redirect_targets_are_checked_against_the_initial_host() {
            let mut req = HttpRequest::new("https://a.example/", 16, Duration::from_secs(10));
            req.redirect.extra_hosts = vec!["cdn.example".into()];
            let policy = req.fetch_policy();
            let mut seen = Vec::new();
            let result = follow_redirects(
                &req,
                &policy,
                &mut ticking(Duration::ZERO),
                &mut |url, _| {
                    seen.push(url.to_owned());
                    Ok(Hop::Redirect {
                        status: 302,
                        location: match seen.len() {
                            1 => "https://cdn.example/x".into(),
                            2 => "/y".into(),
                            _ => "https://b.example/z".into(),
                        },
                    })
                },
            );
            assert!(
                matches!(result, Err(HttpError::RedirectRejected(host)) if host == "b.example")
            );
            assert_eq!(
                seen,
                [
                    "https://a.example/",
                    "https://cdn.example/x",
                    "https://cdn.example/y"
                ]
            );

            req.redirect.max_hops = Some(1);
            let mut sent = 0;
            let result =
                follow_redirects(&req, &policy, &mut ticking(Duration::ZERO), &mut |_, _| {
                    sent += 1;
                    Ok(Hop::Redirect {
                        status: 302,
                        location: "/loop".into(),
                    })
                });
            assert!(matches!(result, Err(HttpError::Status(310))), "{result:?}");
            assert_eq!(sent, 2);

            let post = HttpRequest::post_json(
                "https://a.example/api",
                16,
                Duration::from_secs(1),
                &serde_json::json!({}),
            );
            let mut sent = 0;
            let result = follow_redirects(
                &post,
                &post.fetch_policy(),
                &mut ticking(Duration::ZERO),
                &mut |_, _| {
                    sent += 1;
                    Ok(Hop::Redirect {
                        status: 307,
                        location: "/elsewhere".into(),
                    })
                },
            );
            assert!(matches!(result, Err(HttpError::Status(307))), "{result:?}");
            assert_eq!(sent, 1);
        }

        /// R02：读体阶段超时报 Timeout。服务端先写出部分正文再通知；客户端已读到这部分（进度回调为证），
        /// 说明超时确实发生在读体阶段，而不是收响应头之前。
        #[test]
        fn body_timeout_is_reported_as_timeout() {
            use std::io::{Read, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.set_nonblocking(true).unwrap();
            let address = listener.local_addr().unwrap();
            let (release, wait) = std::sync::mpsc::channel::<()>();
            let (written_tx, written) = std::sync::mpsc::channel::<()>();
            let server = std::thread::spawn(move || {
                let start = std::time::Instant::now();
                let mut socket = loop {
                    match listener.accept() {
                        Ok((socket, _)) => break socket,
                        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                            if wait.try_recv().is_ok() || start.elapsed() > Duration::from_secs(5) {
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(5));
                        }
                        Err(error) => panic!("accept: {error}"),
                    }
                };
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let mut request = [0; 4096];
                assert!(socket.read(&mut request).unwrap() > 0);
                socket
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nx")
                    .unwrap();
                socket.flush().unwrap();
                written_tx.send(()).unwrap();
                let _ = wait.recv_timeout(Duration::from_secs(5));
            });
            let client = ReqwestHttpClient::with_client(
                reqwest::blocking::Client::builder()
                    .no_proxy()
                    .build()
                    .unwrap(),
            );
            let mut read = 0;
            let result = client.fetch_bytes_limited_with_progress(
                &HttpRequest::new(format!("http://{address}/"), 16, Duration::from_secs(1)),
                &mut |bytes, _| read = read.max(bytes),
            );
            let partial_written = written.try_recv().is_ok();
            let _ = release.send(());
            server.join().unwrap();
            assert!(partial_written, "服务端已写出部分正文");
            assert_eq!(read, 1, "超时前已读到部分正文");
            assert!(matches!(result, Err(HttpError::Timeout)), "{result:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// IR2-B-02（C2-12 ⑥）：原先测的是只在测试里用的 `RedirectPolicy::allows_host` 副本；生产跟随
    /// 重定向走 `HttpRequest::fetch_policy()` → [`crate::net::policy::redirect_target`]，这里直接打生产入口。
    #[test]
    fn redirect_policy_allows_same_host_case_insensitively() {
        let req = HttpRequest::new("https://api.example.com/a", 1024, Duration::from_secs(1));
        let policy = req.fetch_policy();
        let from = "https://api.example.com/a";
        assert!(
            crate::net::policy::redirect_target(from, "https://API.Example.com/b", &policy).is_ok()
        );
        assert!(
            crate::net::policy::redirect_target(from, "https://evil.example.com/b", &policy)
                .is_err()
        );
        // 同主机也只跟 https
        assert!(
            crate::net::policy::redirect_target(from, "http://api.example.com/b", &policy).is_err()
        );
    }

    #[test]
    fn redirect_policy_allows_listed_extra_hosts() {
        let mut req = HttpRequest::new("https://api.example.com/a", 1024, Duration::from_secs(1));
        req.redirect = RedirectPolicy {
            extra_hosts: vec!["CDN.example.com".into()],
            max_hops: Some(2),
        };
        let policy = req.fetch_policy();
        let from = "https://api.example.com/a";
        assert!(
            crate::net::policy::redirect_target(from, "https://cdn.example.com/x", &policy).is_ok()
        );
        assert!(
            crate::net::policy::redirect_target(from, "https://img.example.com/x", &policy)
                .is_err()
        );
        assert_eq!(req.redirect.hops(), 2);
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
        stub.route_response(
            "https://x/a",
            HttpResponse {
                status: 304,
                body: Vec::new(),
                etag: Some("\"revision\"".into()),
                last_modified: None,
            },
        );
        let reply = stub
            .fetch_response_limited_with_progress(&req, &mut |_, _| {})
            .unwrap();
        assert_eq!(reply.status, 304);
        assert_eq!(reply.etag.as_deref(), Some("\"revision\""));
        assert!(
            matches!(stub.fetch_bytes_limited(&req), Err(HttpError::Status(304))),
            "旧bytes调用不把304当空正文成功"
        );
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

    /// 只实现必选方法的装饰器。
    #[derive(Debug)]
    struct Passthrough<'a>(&'a dyn HttpClient);

    impl HttpClient for Passthrough<'_> {
        fn fetch_response_limited_with_progress(
            &self,
            req: &HttpRequest,
            progress: &mut dyn FnMut(u64, Option<u64>),
        ) -> Result<HttpResponse, HttpError> {
            self.0.fetch_response_limited_with_progress(req, progress)
        }
    }

    /// 装饰器只实现必选方法：条件头传到里层，304 与 validator 原样回来；里层报的读体进度原样到达；
    /// 简单方法经默认实现同样走装饰器。
    #[test]
    fn decorator_with_only_the_required_method_keeps_conditional_replies_and_progress() {
        let stub = StubHttpClient::new();
        stub.route_response(
            "https://x/cards",
            HttpResponse {
                status: 304,
                body: Vec::new(),
                etag: Some("\"v2\"".into()),
                last_modified: Some("Sat, 07 Nov 2026 00:00:00 GMT".into()),
            },
        );
        stub.route_bytes("https://x/body", vec![7; 5]);
        let decorated = Passthrough(&stub);
        let conditional = HttpRequest::new("https://x/cards", 16, Duration::from_secs(1))
            .with_header("If-None-Match", "\"v1\"");

        let reply = decorated
            .fetch_response_limited_with_progress(&conditional, &mut |_, _| {})
            .expect("304 不算失败");
        assert_eq!(reply.status, 304);
        assert_eq!(reply.etag.as_deref(), Some("\"v2\""));
        assert_eq!(
            reply.last_modified.as_deref(),
            Some("Sat, 07 Nov 2026 00:00:00 GMT")
        );
        assert_eq!(
            stub.last_request("https://x/cards")
                .expect("到了里层")
                .headers,
            conditional.headers
        );

        let mut seen = Vec::new();
        let body = decorated
            .fetch_bytes_limited_with_progress(
                &HttpRequest::new("https://x/body", 16, Duration::from_secs(1)),
                &mut |received, total| seen.push((received, total)),
            )
            .expect("正文");
        assert_eq!(body, vec![7; 5]);
        assert_eq!(seen, [(5, Some(5))], "进度是里层报的");

        assert!(matches!(
            decorated.fetch_bytes_limited(&conditional),
            Err(HttpError::Status(304))
        ));
        assert_eq!(stub.call_count("https://x/cards"), 2);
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

    /// F1-08 / WP-4F：POST JSON 的请求形态——方法、请求体、`Content-Type`、单次尝试；
    /// 测试桩记下最近一次请求，供「请求体里只有公开检索条件」类断言。
    #[test]
    fn post_json_request_carries_method_body_and_content_type() {
        let body = serde_json::json!({ "page": 1, "text_filter": "火球术" });
        let req = HttpRequest::post_json("https://x/api", 1024, Duration::from_secs(3), &body);
        assert_eq!(req.method, HttpMethod::Post);
        assert_eq!(req.max_attempts, 1);
        let sent: serde_json::Value =
            serde_json::from_slice(req.body.as_deref().expect("有请求体")).expect("JSON");
        assert_eq!(sent, body);
        assert!(req
            .fetch_policy()
            .merged_headers()
            .contains(&("Content-Type".to_string(), "application/json".to_string())));
        assert_eq!(
            HttpRequest::new("https://x/a", 1, Duration::from_secs(1)).method,
            HttpMethod::Get,
            "缺省仍是 GET"
        );
        let stub = StubHttpClient::new();
        stub.route_json("https://x/api", &serde_json::json!({ "ok": true }));
        assert!(stub.fetch_json_limited(&req).is_ok());
        let seen = stub.last_request("https://x/api").expect("记下了请求");
        assert_eq!(seen.method, HttpMethod::Post);
        assert_eq!(seen.body, req.body);
        assert!(stub.last_request("https://x/none").is_none());
    }

    #[test]
    fn offline_client_never_succeeds() {
        let req = HttpRequest::new("https://x/a", 16, Duration::from_secs(1));
        assert!(OfflineHttpClient.fetch_bytes_limited(&req).is_err());
    }
}
