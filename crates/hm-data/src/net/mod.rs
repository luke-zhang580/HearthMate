//! 受限 fetch（TS：`archive/electron-ts:src/main/fetchSafe.ts`）。
//!
//! # 本包只提供策略，不发请求
//!
//! [`policy`] 里一行网络 IO 都没有：重定向白名单、重试判据、指数退避时长、
//! 代理规则全是可单测的纯函数；取数失败的类型 [`HttpError`] 也定义在那里。
//!
//! [`http_client`]（`HttpClient` trait 与 reqwest 实现）
//! 提供 `fetch_bytes_limited(req) -> Result<Vec<u8>, HttpError>` 等取数方法（实现方只实现带进度、
//! 保留 304 的 `fetch_response_limited_with_progress`，其余方法默认转调它），
//! 含 `StubHttpClient` / `OfflineHttpClient`，真实传输在 `reqwest-client` feature 后。
//!
//! **两者的分工（集成时定案）**：[`policy`] 是唯一的策略来源，[`http_client`] 只管传输。
//! `ReqwestHttpClient` 把每次请求的 [`HttpRequest`] 投影成 [`FetchPolicy`]
//! （[`HttpRequest::fetch_policy`]），再逐步调用这里的纯函数——
//! 头部合并、重定向判定与目标校验、重试判据、退避时长、尝试次数上限全部走 [`policy`]，
//! 传输层不再有第二份同名逻辑。单次尝试的超时与体积上限由传输层直接按 [`HttpRequest`] 执行。
//!
//! # 实现方该怎么用
//!
//! ```text
//! 每次尝试（这次尝试的所有跳共用 req.timeout 的预算）：
//!   headers = policy.merged_headers()          ← UA 与显式头的合并口径
//!   发请求（redirect: manual、体积上限 req.max_bytes）
//!   is_redirect_status(status) →
//!       POST 不跟随，按原状态码报 HttpError::Status
//!       redirect_target_from_origin(初始 url, 当前 url, Location, policy)?
//!           ← https；主机只认初始主机 + policy.redirect_hosts 显式白名单（不随跳转漂移）；
//!             相对地址按当前 url 解析；带 userinfo 的目标一律拒绝
//!       跳数用完报 HttpError::Status(310)
//!   非 2xx → HttpError::Status(status)
//! 失败后：
//!   retryable(&err) && 次数 < policy.attempts() → 等 policy.backoff(attempt) 再来
//! ```
//!
//! 体积上限**必须在流式阶段执行**：先看 `Content-Length`，声明就超直接拒；
//! 无 `Content-Length` 的 chunked 响应只能边读边数，超了立刻 cancel——
//! 否则一个恶意 / 故障的源能把内存吃光。
//!
//! # TS → Rust 对应表
//!
//! | TS | Rust |
//! | --- | --- |
//! | `FetchPolicy` | [`FetchPolicy`] |
//! | `HttpStatusError` | [`HttpError::Status`] |
//! | `redirectTarget` | [`redirect_target`] |
//! | `retryable` | [`retryable`] |
//! | `sanitizeAttempts` / `sanitizeRetryDelay` | [`FetchPolicy::attempts`] / [`FetchPolicy::retry_base_delay`] |
//! | `withRetry` 的 `baseDelay * 2 ** (attempt - 1)` | [`FetchPolicy::backoff`] |
//! | `fetchAttempt` 的 headers 构造 | [`FetchPolicy::merged_headers`] |
//! | `REDIRECT_STATUSES` / `RETRYABLE_CLIENT_STATUSES` / `MAX_REDIRECTS` | 同名大写常量 |
//! | `HEARTHMATE_USER_AGENT` | [`HEARTHMATE_USER_AGENT`] |
//! | `sanitizeProxyUrl` / `resolveProxyConfig` / `proxyConfigSummary` | 同名 snake_case |
//! | `fetchBytesLimited` / `fetchJsonLimited` / `setDefaultFetch` | [`http_client`] |
//! | `parseMaybeGzJson` | 同上（gzip 解码属云缓存路径） |
//!
//! # 慢网与镜像（F1-08 / WP-4F，TS 版没有）
//!
//! - [`health`]：所有出站请求的记账与「离线快照模式」判定（接连超时 / 连不上 → 收紧超时、取消重试，
//!   定时放一个试探）；hm-app 把 [`HealthTrackingHttpClient`] 套在生产客户端外面。
//! - [`sources`]：卡库 / 卡图 / 国服官网卡库的基址，可在 `cloud-endpoints.json` 里覆盖成镜像。
//! - [`breaker`]：连续失败熔断（官网卡图检索、国服官网卡库兜底）。
//!
//! # 「跟随系统」代理（IR2-D-02，TS 版由 Chromium 网络栈代劳）
//!
//! [`system_proxy`]：PAC 结果串 / 注册表固定代理 / 绕过列表的解析与匹配、WPAD → PAC → 固定代理 → 直连的
//! 优先级、自动来源失败退避——全是纯函数。Windows 上的 WinHTTP 调用与按「scheme + host」的缓存在
//! hm-app `system_proxy`。

pub mod breaker;
pub mod health;
pub mod http_client;
pub mod policy;
pub mod sources;
pub mod system_proxy;

#[cfg(any(test, feature = "test-support"))]
pub use http_client::StubHttpClient;
pub use http_client::{
    gunzip_limited, parse_maybe_gz_json, HttpClient, HttpError, HttpMethod, HttpRequest,
    OfflineHttpClient, RedirectPolicy,
};

// F1-08 / WP-4F：慢网判定（离线快照模式）与数据源基址覆盖
pub use health::{HealthTrackingHttpClient, NetHealthPolicy, NetHealthStatus, NetHealthTracker};
pub use sources::{load_data_source_bases, DataSourceBases, DataSourcesLoadResult};

pub use policy::{
    is_redirect_status, proxy_config_summary, redirect_target, resolve_proxy_config, retryable,
    sanitize_proxy_url, FetchPolicy, ProxyConfig, DEFAULT_FETCH_TIMEOUT_MS,
    DEFAULT_RETRY_BASE_DELAY_MS, HEARTHMATE_USER_AGENT, MAX_ATTEMPTS_CAP, MAX_REDIRECTS,
    MAX_RETRY_DELAY_MS, PROXY_BYPASS_RULES, PROXY_MODES, REDIRECT_STATUSES,
    RETRYABLE_CLIENT_STATUSES,
};
