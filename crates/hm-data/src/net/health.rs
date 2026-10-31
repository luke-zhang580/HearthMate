//! 数据源网络健康度：慢网判定 + 超时策略（F1-08 / D-21，WP-4F）。
//!
//! 大陆网络下访问境外 CDN 的典型症状不是「慢慢下完」，而是连接挂着直到超时、或被重置。
//! 这时每张卡图等 10 s、卡库重试 3×15 s，只会让界面一直转圈，最后照样落回随包快照。
//! 本模块在**所有**出站请求上记账，接连超时 / 连不上就进入「离线快照模式」：
//!
//! - 小请求（卡图、build 探测、官网 / 云统计 JSON）单次超时收紧到 [`NetHealthPolicy::fast_timeout`]；
//! - 大请求（卡表正文这类 `max_bytes` 超过 [`NetHealthPolicy::bulk_bytes`] 的）不缩超时——
//!   慢链路上缩了只会必然失败——但不再重试；
//! - 每隔 [`NetHealthPolicy::probe_interval_ms`] 放一个请求按原超时去试探，应答了就算恢复的证据；
//! - 状态页据 [`NetHealthStatus::slow`] 提示「离线快照模式」（hm-app 的 `HsVM.netHealth`）。
//!
//! 判据只看「有没有应答」：服务端回了任何 HTTP 状态（含 404 / 5xx）、体积超限、重定向被拒，
//! 都说明网络是通的，记 [`NetSample::Answered`]；本端超时与传输层失败（DNS / 连接 / 重置 / TLS）
//! 才是坏样本。应答得慢但应答了的链路不会被判成慢网，超时也就不会被缩短。
//!
//! 纯逻辑在 [`NetHealth`]（时间一律由参数传入，单测不碰真时钟）；线程安全的外壳是
//! [`NetHealthTracker`]（时钟可注入）；[`HealthTrackingHttpClient`] 把它套在任意
//! [`HttpClient`] 外面，按当前状态改写请求的超时与尝试次数并记下结果。
//!
//! 锁：[`NetHealthTracker`] 内部一把 `std::sync::Mutex`，只在判定 / 记账的几条语句内持有，
//! **从不跨网络、也从不在持有时去取别的锁**（叶子锁）。

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::net::http_client::{HttpClient, HttpError, HttpRequest};

/// 一次请求的观测结果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetSample {
    /// 服务端应答了（任何 HTTP 状态 / 体积超限 / 重定向被拒）：网络是通的。
    Answered,
    /// 本端超时。
    Timeout,
    /// 传输层失败（DNS / 连接被拒 / 重置 / TLS / 读体中断）。
    Unreachable,
}

impl NetSample {
    /// 取数结果 → 样本。
    #[must_use]
    pub fn of_result<T>(result: &Result<T, HttpError>) -> Self {
        match result {
            Ok(_) => Self::Answered,
            Err(err) => Self::of_error(err),
        }
    }

    /// 错误 → 样本。
    #[must_use]
    pub fn of_error(err: &HttpError) -> Self {
        match err {
            HttpError::Timeout => Self::Timeout,
            HttpError::Network(_) => Self::Unreachable,
            HttpError::Status(_) | HttpError::TooLarge { .. } | HttpError::RedirectRejected(_) => {
                Self::Answered
            }
        }
    }

    /// 坏样本（超时 / 连不上）。
    #[must_use]
    pub fn is_bad(self) -> bool {
        !matches!(self, Self::Answered)
    }
}

/// 判定与超时策略的参数。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetHealthPolicy {
    /// 接连这么多个坏样本 → 进入离线快照模式。
    pub enter_after_bad: u32,
    /// 离线快照模式下接连这么多个应答 → 恢复。
    pub exit_after_good: u32,
    /// 离线快照模式下小请求的单次超时上限。
    pub fast_timeout: Duration,
    /// `max_bytes` 超过它的请求算大请求：不缩超时，只取消重试。
    pub bulk_bytes: u64,
    /// 离线快照模式下每隔多久放一个请求按原超时试探（毫秒）。
    pub probe_interval_ms: i64,
    /// 状态统计的滑动窗口大小。
    pub window: usize,
}

impl Default for NetHealthPolicy {
    fn default() -> Self {
        Self {
            enter_after_bad: 3,
            exit_after_good: 2,
            fast_timeout: Duration::from_millis(4_000),
            bulk_bytes: 8 * 1024 * 1024,
            probe_interval_ms: 2 * 60 * 1000,
            window: 12,
        }
    }
}

/// 按当前状态改写后的请求参数。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestPlan {
    /// 单次尝试超时。
    pub timeout: Option<Duration>,
    /// 总尝试次数。
    pub max_attempts: u32,
    /// 这是离线快照模式下的试探请求（按原超时放行）。
    pub probe: bool,
}

/// 状态快照（状态页 / 诊断）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NetHealthStatus {
    /// 是否处于离线快照模式。
    pub slow: bool,
    /// 进入离线快照模式的时刻（epoch ms）；不在该模式时 `None`。
    pub slow_since: Option<i64>,
    /// 窗口内的坏样本数。
    pub bad_in_window: usize,
    /// 窗口内的样本总数。
    pub samples_in_window: usize,
}

/// 慢网判定的纯状态机（时间由调用方传入）。
#[derive(Debug, Clone)]
pub struct NetHealth {
    policy: NetHealthPolicy,
    window: VecDeque<NetSample>,
    consecutive_bad: u32,
    consecutive_good: u32,
    slow_since: Option<i64>,
    next_probe_at: i64,
}

impl Default for NetHealth {
    fn default() -> Self {
        Self::new(NetHealthPolicy::default())
    }
}

impl NetHealth {
    #[must_use]
    pub fn new(policy: NetHealthPolicy) -> Self {
        Self {
            policy,
            window: VecDeque::new(),
            consecutive_bad: 0,
            consecutive_good: 0,
            slow_since: None,
            next_probe_at: 0,
        }
    }

    /// 策略参数。
    #[must_use]
    pub fn policy(&self) -> &NetHealthPolicy {
        &self.policy
    }

    /// 是否处于离线快照模式。
    #[must_use]
    pub fn is_slow(&self) -> bool {
        self.slow_since.is_some()
    }

    /// 状态快照。
    #[must_use]
    pub fn status(&self) -> NetHealthStatus {
        NetHealthStatus {
            slow: self.is_slow(),
            slow_since: self.slow_since,
            bad_in_window: self.window.iter().filter(|s| s.is_bad()).count(),
            samples_in_window: self.window.len(),
        }
    }

    /// 记一个样本；返回模式是否因此翻转。
    pub fn record(&mut self, sample: NetSample, now_ms: i64) -> bool {
        let was_slow = self.is_slow();
        self.window.push_back(sample);
        while self.window.len() > self.policy.window.max(1) {
            self.window.pop_front();
        }
        if sample.is_bad() {
            self.consecutive_bad = self.consecutive_bad.saturating_add(1);
            self.consecutive_good = 0;
            if !was_slow && self.consecutive_bad >= self.policy.enter_after_bad.max(1) {
                self.slow_since = Some(now_ms);
                self.next_probe_at = now_ms.saturating_add(self.policy.probe_interval_ms);
            }
        } else {
            self.consecutive_good = self.consecutive_good.saturating_add(1);
            self.consecutive_bad = 0;
            if was_slow && self.consecutive_good >= self.policy.exit_after_good.max(1) {
                self.slow_since = None;
            }
        }
        was_slow != self.is_slow()
    }

    /// 按当前状态改写一次请求的超时与尝试次数（离线快照模式下可能顺带占用一次试探名额）。
    pub fn plan(
        &mut self,
        timeout: Option<Duration>,
        max_attempts: u32,
        max_bytes: u64,
        now_ms: i64,
    ) -> RequestPlan {
        if !self.is_slow() {
            return RequestPlan {
                timeout,
                max_attempts,
                probe: false,
            };
        }
        if now_ms >= self.next_probe_at {
            self.next_probe_at = now_ms.saturating_add(self.policy.probe_interval_ms);
            return RequestPlan {
                timeout,
                max_attempts: 1,
                probe: true,
            };
        }
        let fast = self.policy.fast_timeout;
        let timeout = if max_bytes > self.policy.bulk_bytes {
            timeout
        } else {
            Some(timeout.map_or(fast, |t| t.min(fast)))
        };
        RequestPlan {
            timeout,
            max_attempts: 1,
            probe: false,
        }
    }

    /// 界面侧「等一次回源」的预算（卡图协议请求）：离线快照模式下收紧到快超时。
    #[must_use]
    pub fn wait_budget(&self, base: Duration) -> Duration {
        if self.is_slow() {
            base.min(self.policy.fast_timeout)
        } else {
            base
        }
    }

    /// 清空记账（换了代理 / 网络路径之后重新判定）。
    pub fn reset(&mut self) {
        *self = Self::new(self.policy.clone());
    }
}

/// 墙钟（epoch 毫秒）注入点。
pub type NowFn = Arc<dyn Fn() -> i64 + Send + Sync>;

/// [`NetHealth`] 的线程安全外壳（进程内一份，所有取数客户端共用）。
pub struct NetHealthTracker {
    inner: Mutex<NetHealth>,
    now: NowFn,
    /// 模式翻转过、还没广播（hm-app 的 flush 循环取走）。
    changed: AtomicBool,
}

impl std::fmt::Debug for NetHealthTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NetHealthTracker")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl Default for NetHealthTracker {
    fn default() -> Self {
        Self::new(NetHealthPolicy::default())
    }
}

impl NetHealthTracker {
    /// 系统时钟。
    #[must_use]
    pub fn new(policy: NetHealthPolicy) -> Self {
        Self::with_clock(policy, Arc::new(crate::clock::system_now_ms))
    }

    /// 注入时钟（测试）。
    #[must_use]
    pub fn with_clock(policy: NetHealthPolicy, now: NowFn) -> Self {
        Self {
            inner: Mutex::new(NetHealth::new(policy)),
            now,
            changed: AtomicBool::new(false),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut NetHealth) -> R) -> R {
        let mut guard = self
            .inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        f(&mut guard)
    }

    /// 按当前状态改写一份请求（原请求不动）。
    #[must_use]
    pub fn planned(&self, req: &HttpRequest) -> HttpRequest {
        let now = (self.now)();
        let plan = self.with(|h| h.plan(req.timeout, req.max_attempts, req.max_bytes, now));
        let mut out = req.clone();
        out.timeout = plan.timeout;
        out.max_attempts = plan.max_attempts;
        out
    }

    /// 记一个样本。
    pub fn record(&self, sample: NetSample) {
        let now = (self.now)();
        if self.with(|h| h.record(sample, now)) {
            self.changed.store(true, Ordering::Release);
        }
    }

    /// 状态快照。
    #[must_use]
    pub fn status(&self) -> NetHealthStatus {
        self.with(|h| h.status())
    }

    /// 界面侧等待预算（见 [`NetHealth::wait_budget`]）。
    #[must_use]
    pub fn wait_budget(&self, base: Duration) -> Duration {
        self.with(|h| h.wait_budget(base))
    }

    /// 清空记账；原先在离线快照模式里的，同样算一次翻转（要广播）。
    pub fn reset(&self) {
        let was_slow = self.with(|h| {
            let was = h.is_slow();
            h.reset();
            was
        });
        if was_slow {
            self.changed.store(true, Ordering::Release);
        }
    }

    /// 取走「模式翻转过」标记。
    pub fn take_changed(&self) -> bool {
        self.changed.swap(false, Ordering::AcqRel)
    }
}

/// 记账装饰器：按 [`NetHealthTracker`] 的状态改写请求，并把结果记回去。
#[derive(Debug)]
pub struct HealthTrackingHttpClient {
    inner: Arc<dyn HttpClient>,
    health: Arc<NetHealthTracker>,
}

impl HealthTrackingHttpClient {
    #[must_use]
    pub fn new(inner: Arc<dyn HttpClient>, health: Arc<NetHealthTracker>) -> Self {
        Self { inner, health }
    }
}

impl HttpClient for HealthTrackingHttpClient {
    fn fetch_response_limited_with_progress(
        &self,
        req: &HttpRequest,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<super::http_client::HttpResponse, HttpError> {
        let planned = self.health.planned(req);
        let out = self
            .inner
            .fetch_response_limited_with_progress(&planned, progress);
        self.health.record(NetSample::of_result(&out));
        out
    }

    fn fetch_bytes_limited(&self, req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
        let planned = self.health.planned(req);
        let out = self.inner.fetch_bytes_limited(&planned);
        self.health.record(NetSample::of_result(&out));
        out
    }

    fn fetch_bytes_limited_with_progress(
        &self,
        req: &HttpRequest,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<Vec<u8>, HttpError> {
        let planned = self.health.planned(req);
        let out = self
            .inner
            .fetch_bytes_limited_with_progress(&planned, progress);
        self.health.record(NetSample::of_result(&out));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicI64;

    const SMALL: u64 = 2 * 1024 * 1024;
    const BULK: u64 = 64 * 1024 * 1024;
    const T0: i64 = 1_800_000_000_000;

    fn secs(n: u64) -> Option<Duration> {
        Some(Duration::from_secs(n))
    }

    #[test]
    fn samples_classify_answers_versus_transport_failures() {
        assert_eq!(NetSample::of_error(&HttpError::Timeout), NetSample::Timeout);
        assert_eq!(
            NetSample::of_error(&HttpError::Network("reset".into())),
            NetSample::Unreachable
        );
        // 服务端回了话（哪怕是 404 / 5xx）就说明网络是通的
        for answered in [
            HttpError::Status(404),
            HttpError::Status(503),
            HttpError::TooLarge {
                actual: 9,
                limit: 1,
            },
            HttpError::RedirectRejected("evil".into()),
        ] {
            assert_eq!(NetSample::of_error(&answered), NetSample::Answered);
        }
        assert_eq!(
            NetSample::of_result::<Vec<u8>>(&Ok(Vec::new())),
            NetSample::Answered
        );
    }

    #[test]
    fn three_consecutive_bad_samples_enter_slow_mode() {
        let mut h = NetHealth::default();
        assert!(!h.record(NetSample::Timeout, T0));
        assert!(!h.record(NetSample::Unreachable, T0 + 1));
        assert!(!h.is_slow(), "两个坏样本还不够");
        assert!(h.record(NetSample::Timeout, T0 + 2), "第三个坏样本翻转");
        let st = h.status();
        assert!(st.slow);
        assert_eq!(st.slow_since, Some(T0 + 2));
        assert_eq!((st.bad_in_window, st.samples_in_window), (3, 3));
    }

    #[test]
    fn an_answer_breaks_the_bad_streak() {
        let mut h = NetHealth::default();
        h.record(NetSample::Timeout, T0);
        h.record(NetSample::Timeout, T0);
        h.record(NetSample::Answered, T0);
        h.record(NetSample::Timeout, T0);
        h.record(NetSample::Timeout, T0);
        assert!(!h.is_slow(), "中间有应答，坏样本不连续");
    }

    #[test]
    fn two_answers_in_slow_mode_recover() {
        let mut h = NetHealth::default();
        for _ in 0..3 {
            h.record(NetSample::Timeout, T0);
        }
        assert!(h.is_slow());
        assert!(!h.record(NetSample::Answered, T0 + 10));
        assert!(h.is_slow(), "一个应答不够");
        assert!(h.record(NetSample::Answered, T0 + 20), "第二个应答恢复");
        assert_eq!(h.status().slow_since, None);
    }

    #[test]
    fn normal_mode_leaves_requests_untouched() {
        let mut h = NetHealth::default();
        let plan = h.plan(secs(10), 3, SMALL, T0);
        assert_eq!(
            plan,
            RequestPlan {
                timeout: secs(10),
                max_attempts: 3,
                probe: false
            }
        );
        assert_eq!(
            h.wait_budget(Duration::from_secs(10)),
            Duration::from_secs(10)
        );
    }

    #[test]
    fn slow_mode_shortens_small_requests_and_drops_retries() {
        let mut h = NetHealth::default();
        for _ in 0..3 {
            h.record(NetSample::Timeout, T0);
        }
        let small = h.plan(secs(15), 2, SMALL, T0 + 1);
        assert_eq!(small.timeout, Some(Duration::from_millis(4_000)));
        assert_eq!(small.max_attempts, 1);
        assert!(!small.probe);
        // 本来就更短的超时不被拉长
        assert_eq!(
            h.plan(Some(Duration::from_millis(1_500)), 1, SMALL, T0 + 2)
                .timeout,
            Some(Duration::from_millis(1_500))
        );
        // 不限时的小请求也要有上限
        assert_eq!(
            h.plan(None, 1, SMALL, T0 + 3).timeout,
            Some(Duration::from_millis(4_000))
        );
        // 大请求：超时照旧（慢链路上缩了必然失败），但不再重试
        let bulk = h.plan(secs(15), 3, BULK, T0 + 4);
        assert_eq!(bulk.timeout, secs(15));
        assert_eq!(bulk.max_attempts, 1);
        assert_eq!(
            h.wait_budget(Duration::from_secs(10)),
            Duration::from_secs(4)
        );
    }

    #[test]
    fn slow_mode_releases_one_full_timeout_probe_per_interval() {
        let mut h = NetHealth::default();
        for _ in 0..3 {
            h.record(NetSample::Timeout, T0);
        }
        let interval = h.policy().probe_interval_ms;
        assert!(!h.plan(secs(10), 1, SMALL, T0 + interval - 1).probe);
        let probe = h.plan(secs(10), 3, SMALL, T0 + interval);
        assert!(probe.probe, "到点放一个试探");
        assert_eq!(probe.timeout, secs(10), "试探按原超时");
        assert_eq!(probe.max_attempts, 1);
        assert!(
            !h.plan(secs(10), 1, SMALL, T0 + interval + 1).probe,
            "同一个间隔只放一个"
        );
        assert!(h.plan(secs(10), 1, SMALL, T0 + 2 * interval).probe);
    }

    #[test]
    fn window_is_bounded_and_reset_clears_everything() {
        let mut h = NetHealth::new(NetHealthPolicy {
            window: 4,
            ..NetHealthPolicy::default()
        });
        for _ in 0..10 {
            h.record(NetSample::Timeout, T0);
        }
        assert_eq!(h.status().samples_in_window, 4);
        h.reset();
        assert_eq!(h.status(), NetHealthStatus::default());
        assert_eq!(h.policy().window, 4, "reset 保留策略参数");
    }

    /// 测试用传输：按脚本返回结果，并记下收到的每个请求（看被改写后的超时）。
    #[derive(Debug, Default)]
    struct Scripted {
        results: Mutex<VecDeque<Result<Vec<u8>, HttpError>>>,
        seen: Mutex<Vec<HttpRequest>>,
    }

    impl Scripted {
        fn push(&self, result: Result<Vec<u8>, HttpError>) {
            self.results.lock().expect("锁").push_back(result);
        }
        fn last_seen(&self) -> HttpRequest {
            self.seen
                .lock()
                .expect("锁")
                .last()
                .cloned()
                .expect("收到过请求")
        }
    }

    impl HttpClient for Scripted {
        fn fetch_bytes_limited(&self, req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
            self.seen.lock().expect("锁").push(req.clone());
            self.results
                .lock()
                .expect("锁")
                .pop_front()
                .unwrap_or(Err(HttpError::Status(404)))
        }
    }

    #[test]
    fn decorator_records_outcomes_and_rewrites_requests() {
        let clock = Arc::new(AtomicI64::new(T0));
        let now = {
            let clock = Arc::clone(&clock);
            Arc::new(move || clock.load(Ordering::SeqCst)) as NowFn
        };
        let health = Arc::new(NetHealthTracker::with_clock(
            NetHealthPolicy::default(),
            now,
        ));
        let wire = Arc::new(Scripted::default());
        let client = HealthTrackingHttpClient::new(wire.clone(), Arc::clone(&health));
        let req = HttpRequest::new("https://art.example/x.png", SMALL, Duration::from_secs(10))
            .with_attempts(2, Duration::from_millis(100));

        // 正常：请求原样透传
        wire.push(Ok(vec![1]));
        assert!(client.fetch_bytes_limited(&req).is_ok());
        assert_eq!(wire.last_seen().timeout, secs(10));
        assert_eq!(wire.last_seen().max_attempts, 2);
        assert!(!health.take_changed());

        // 三次超时 → 离线快照模式，且只报一次翻转
        for _ in 0..3 {
            wire.push(Err(HttpError::Timeout));
            assert!(client.fetch_bytes_limited(&req).is_err());
        }
        assert!(health.status().slow);
        assert!(health.take_changed());
        assert!(!health.take_changed(), "标记取走即清");

        // 之后的小请求被收紧
        wire.push(Err(HttpError::Timeout));
        let _ = client.fetch_bytes_limited(&req);
        assert_eq!(wire.last_seen().timeout, Some(Duration::from_millis(4_000)));
        assert_eq!(wire.last_seen().max_attempts, 1);

        // 到点的试探按原超时；试探与下一个请求都应答了 → 恢复
        clock.store(
            T0 + NetHealthPolicy::default().probe_interval_ms,
            Ordering::SeqCst,
        );
        wire.push(Ok(vec![1]));
        assert!(client.fetch_bytes_limited(&req).is_ok());
        assert_eq!(wire.last_seen().timeout, secs(10), "试探按原超时");
        wire.push(Err(HttpError::Status(404)));
        let _ = client.fetch_bytes_limited(&req);
        assert!(!health.status().slow, "404 也是应答：恢复");
        assert!(health.take_changed());
    }

    #[test]
    fn progress_path_is_tracked_too() {
        let health = Arc::new(NetHealthTracker::default());
        let wire = Arc::new(Scripted::default());
        let client = HealthTrackingHttpClient::new(wire.clone(), Arc::clone(&health));
        let req = HttpRequest::new(
            "https://api.example/cards.json",
            BULK,
            Duration::from_secs(15),
        );
        for _ in 0..3 {
            wire.push(Err(HttpError::Network("connection reset".into())));
            let _ = client.fetch_bytes_limited_with_progress(&req, &mut |_, _| {});
        }
        assert!(health.status().slow);
        assert!(health.take_changed());
        health.reset();
        assert!(!health.status().slow);
        assert!(health.take_changed(), "reset 退出离线快照模式也要广播");
        health.reset();
        assert!(!health.take_changed(), "本来就正常时 reset 不算翻转");
        let stub = Arc::new(crate::net::http_client::StubHttpClient::new());
        stub.route_response(
            &req.url,
            crate::net::http_client::HttpResponse {
                status: 304,
                body: Vec::new(),
                etag: Some("\"v1\"".into()),
                last_modified: None,
            },
        );
        let client = HealthTrackingHttpClient::new(stub, health.clone());
        let reply = client
            .fetch_response_limited_with_progress(&req, &mut |_, _| {})
            .unwrap();
        assert_eq!(reply.status, 304);
        assert_eq!(
            reply.etag.as_deref(),
            Some("\"v1\""),
            "健康装饰器须透传响应头"
        );
        assert!(!health.status().slow);
    }
}
