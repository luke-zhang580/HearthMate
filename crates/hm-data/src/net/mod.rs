//! 受限 fetch（TS：`src/main/fetchSafe.ts`）。
//!
//! # 本包只提供策略，不发请求
//!
//! [`policy`] 里一行网络 IO 都没有：重定向白名单、重试判据、指数退避时长、
//! 体积上限、代理规则全是可单测的纯函数。
//!
//! **`net/http_client.rs`（`HttpClient` trait 与 reqwest 实现）归 W1-cards-cloud**：
//! 那边已落地 `fetch_bytes_limited(url, opts) -> Result<FetchResult>`，
//! 含 `StubHttpClient` / `OfflineHttpClient`，真实传输在 `reqwest-client` feature 后。
//! 本包（W1-stores）刻意不再写同名文件，避免两份 trait 打架；
//! 该实现按下表调用这里的纯函数即可拿到与 TS 完全一致的策略行为。
//!
//! # 实现方该怎么用
//!
//! ```text
//! 每次尝试：
//!   headers = policy.merged_headers()          ← UA 与显式头的合并口径
//!   发请求（redirect: manual、timeout = policy.timeout、体积上限 policy.max_bytes）
//!   is_redirect_status(status) →
//!       redirect_target(当前 url, Location, policy)?   ← https + 同主机/白名单校验
//!       跳数 > MAX_REDIRECTS 就按原状态码报 NetError::HttpStatus
//!   非 2xx → NetError::HttpStatus(status)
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
//! | `HttpStatusError` | [`NetError::HttpStatus`] |
//! | `redirectTarget` | [`redirect_target`] |
//! | `retryable` | [`retryable`] |
//! | `sanitizeAttempts` / `sanitizeRetryDelay` | [`FetchPolicy::attempts`] / [`FetchPolicy::retry_base_delay`] |
//! | `withRetry` 的 `baseDelay * 2 ** (attempt - 1)` | [`FetchPolicy::backoff`] |
//! | `fetchAttempt` 的 headers 构造 | [`FetchPolicy::merged_headers`] |
//! | `REDIRECT_STATUSES` / `RETRYABLE_CLIENT_STATUSES` / `MAX_REDIRECTS` | 同名大写常量 |
//! | `HEARTHMATE_USER_AGENT` | [`HEARTHMATE_USER_AGENT`] |
//! | `sanitizeProxyUrl` / `resolveProxyConfig` / `proxyConfigSummary` | 同名 snake_case |
//! | `fetchBytesLimited` / `fetchJsonLimited` / `setDefaultFetch` | W1-cards-cloud 的 `http_client.rs` |
//! | `parseMaybeGzJson` | 同上（gzip 解码属云缓存路径） |

pub mod policy;

pub use policy::{
    is_redirect_status, proxy_config_summary, redirect_target, resolve_proxy_config, retryable,
    sanitize_proxy_url, FetchPolicy, NetError, ProxyConfig, DEFAULT_RETRY_BASE_DELAY_MS,
    HEARTHMATE_USER_AGENT, MAX_ATTEMPTS_CAP, MAX_REDIRECTS, MAX_RETRY_DELAY_MS, PROXY_BYPASS_RULES,
    PROXY_MODES, REDIRECT_STATUSES, RETRYABLE_CLIENT_STATUSES,
};
