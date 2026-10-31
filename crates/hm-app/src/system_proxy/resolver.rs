//! 「跟随系统」代理的逐地址解析器：结果缓存 + 专用解析线程 + 自动来源退避（IR2-D-02）。
//!
//! 与平台无关（自动来源的解析后端是 trait）：生产后端是 WinHTTP（子模块 `winhttp`，`cfg(windows)`），
//! 单测用脚本化替身，所以本模块在 Linux 上也编、也测（`cfg(all(feature = "reqwest-net", any(windows, test)))`）。
//!
//! # 回调里不做长阻塞
//!
//! [`SystemProxyResolver::proxy_for`] 是 `reqwest::Proxy::custom` 的回调体，同步执行，跑在 reqwest 阻塞客户端
//! 的内部运行时线程上（建连前 `ConnectorService::call` 里调用；同一客户端的全部在途请求共用这条线程，
//! http 目标另在组请求头时再调两次）。WPAD 探测失败要几秒、PAC 下载看网络，直接在回调里调 WinHTTP 会把
//! 所有请求一起卡住。所以：
//!
//! - 结果按 `scheme://host[:port]` 缓存 [`CACHE_TTL_MS`]；过期后**先用旧值**、交后台刷新，不等；
//! - 未命中时把解析交给专用线程（`hm-proxy-resolve`，串行调后端），回调等它落结果；等不到就这一次
//!   按回落口径（固定代理 / 直连）走，并记一条立即过期的临时条目——之后的请求直接用它、不再等，
//!   解析线程完成后覆盖；
//! - **等待预算是一轮共用的，不按主机各算**（NEW-integ-01）：第一个要等的回调定下截止时刻
//!   （此刻 + [`WAIT_BUDGET`]），之后未命中的新主机都只等到同一时刻为止，过了就一进来直接回落；
//!   解析线程把队列清空（追上了）才重置。回调串行跑在同一条线程上，所以一轮里 N 个新主机合计最多卡
//!   一个预算，而不是 N 个——首次 WPAD 探测慢（DHCP / DNS 超时）时，启动期的卡库 / 卡图 / 云统计 / 更新检查
//!   不会逐个叠加成十几秒的停顿，也不会因此攒够超时坏样本进「离线快照模式」；
//! - 只为「还没失败过」的自动来源等（首次探测 / 已知可用）：WPAD / PAC 都失败过、这次只是退避到期重试时，
//!   回落本来就是这段时间一直在用的口径，重试交后台、回调不等；解析线程不在了（发送失败）也不等；
//! - WPAD / PAC 各自失败退避（[`AutoProxyBackoff`]：30 s 起翻倍、封顶 15 min），退避期内不调后端，直接回落；
//!   回落结果只缓存到最近一次重试时刻（至多 [`FALLBACK_TTL_MS`]），自动来源恢复后很快切回；
//! - [`SystemProxyResolver::prewarm`]：建客户端时先排一个常用主机，让 PAC 下载 / WPAD 探测在首个真实请求前跑完。
//!
//! 线程的生命周期跟着解析器走：解析器（在 reqwest 客户端的代理回调里）析构 → 发送端关闭 → 线程收完
//! 手头这一项后退出。线程只持有共享状态，不持有解析器本身，没有引用环。

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::{mpsc, Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use hm_data::net::system_proxy::{
    is_implicit_bypass, winhttp_error_label, AutoProxyAnswer, AutoProxyBackoff, AutoProxySource,
    ProxyChoice, ProxyTarget, SystemProxyPlan, SystemProxyRoute,
};

/// 自动来源解析成功的结果缓存多久（毫秒）。过期后先用旧值、后台刷新。
pub(crate) const CACHE_TTL_MS: i64 = 5 * 60_000;
/// 回落结果（自动来源失败 / 退避中）最多缓存多久；实际取它与最近一次重试时刻的较早者。
pub(crate) const FALLBACK_TTL_MS: i64 = 60_000;
/// 一轮未命中（解析线程追上之前）回调合计最多等解析线程多久——一轮共用，不按主机各算（NEW-integ-01）。
pub(crate) const WAIT_BUDGET: Duration = Duration::from_secs(3);
/// 缓存条数上限（超出先剔过期的，仍超就清空）。
const CACHE_MAX: usize = 512;

/// 自动来源解析失败：WinHTTP 错误码（`GetLastError`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoProxyFailure {
    /// WinHTTP / Win32 错误码。
    pub code: u32,
}

/// 自动来源（WPAD / PAC）的解析后端。只在解析线程里构造和调用，所以不要求 `Send`。
pub trait AutoProxyBackend {
    /// 用 `source` 为 `query_url` 解析代理。可能很慢（WPAD 探测 / PAC 下载），只在解析线程里调。
    ///
    /// # Errors
    /// 探测不到脚本、脚本下载 / 执行失败、系统自动代理服务出错等，带 WinHTTP 错误码。
    fn resolve(
        &mut self,
        source: &AutoProxySource,
        query_url: &str,
    ) -> Result<AutoProxyAnswer, AutoProxyFailure>;
}

/// 单调毫秒时钟（生产以解析器创建时刻为零点；单测可拨）。
pub(crate) type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

#[derive(Debug, Clone)]
struct CacheEntry {
    choice: ProxyChoice,
    expires_at: i64,
}

#[derive(Debug, Default)]
struct State {
    cache: HashMap<String, CacheEntry>,
    /// 已排队 / 正在解析的键（同键只排一次）。
    pending: HashSet<String>,
    wpad: AutoProxyBackoff,
    pac: AutoProxyBackoff,
    /// 最近一次报告过的（路由, 选择）：变了才写日志与诊断摘要。
    reported: Option<(SystemProxyRoute, ProxyChoice)>,
    /// 本轮未命中等待的共同截止时刻（NEW-integ-01）：第一个要等的回调定下（此刻 + 预算），之后未命中的
    /// 新键都只等到这一刻；过了就不再等、直接回落。解析线程把 `pending` 清空时重置为 `None`。
    wait_deadline: Option<Instant>,
}

#[derive(Debug, Default)]
struct Shared {
    state: Mutex<State>,
    /// 解析线程每落一条结果就 `notify_all`。
    done: Condvar,
}

#[derive(Debug)]
struct Job {
    key: String,
    target: ProxyTarget,
}

/// 「跟随系统」代理解析器：见[模块头](self)。
pub struct SystemProxyResolver {
    plan: SystemProxyPlan,
    shared: Arc<Shared>,
    /// 解析线程的任务口；没有自动来源（只有固定代理 / 直连）或线程起不来时为 `None`。
    jobs: Option<mpsc::Sender<Job>>,
    clock: Clock,
    budget: Duration,
}

impl std::fmt::Debug for SystemProxyResolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemProxyResolver")
            .field("plan", &self.plan.summary())
            .field("worker", &self.jobs.is_some())
            .field("budget", &self.budget)
            .finish_non_exhaustive()
    }
}

/// 取状态锁；毒化时照用（状态只是缓存与退避计数，最坏多解析一次）。
fn lock(shared: &Shared) -> MutexGuard<'_, State> {
    shared.state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl SystemProxyResolver {
    /// 建解析器；计划里有自动来源时起解析线程（`backend` 在线程里构造、只在线程里用）。
    pub fn new<F, B>(plan: SystemProxyPlan, backend: F) -> Arc<Self>
    where
        F: FnOnce() -> B + Send + 'static,
        B: AutoProxyBackend + 'static,
    {
        let epoch = Instant::now();
        let clock: Clock =
            Arc::new(move || i64::try_from(epoch.elapsed().as_millis()).unwrap_or(i64::MAX));
        Self::with_clock(plan, backend, clock, WAIT_BUDGET)
    }

    /// 同 [`Self::new`]，时钟与等待预算可注入（单测）。
    pub(crate) fn with_clock<F, B>(
        plan: SystemProxyPlan,
        backend: F,
        clock: Clock,
        budget: Duration,
    ) -> Arc<Self>
    where
        F: FnOnce() -> B + Send + 'static,
        B: AutoProxyBackend + 'static,
    {
        let shared = Arc::new(Shared::default());
        let jobs = if plan.has_auto() {
            spawn_worker(
                plan.clone(),
                backend,
                Arc::clone(&shared),
                Arc::clone(&clock),
            )
        } else {
            None
        };
        Arc::new(Self {
            plan,
            shared,
            jobs,
            clock,
            budget,
        })
    }

    /// `reqwest::Proxy::custom` 的回调体：这次请求走哪个代理（reqwest 代理 URL；`None` = 直连）。
    ///
    /// 非 http(s)、本机地址（[`is_implicit_bypass`]）一律直连，不问 PAC。
    #[must_use]
    pub fn proxy_for(&self, scheme: &str, host: &str, port: Option<u16>) -> Option<String> {
        if !(scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"))
            || host.is_empty()
            || is_implicit_bypass(host)
        {
            return None;
        }
        self.decide(&ProxyTarget::new(scheme, host, port))
            .reqwest_url()
    }

    /// 先排一次解析（不等结果）：让 PAC 下载 / WPAD 探测在首个真实请求之前跑完。
    pub fn prewarm(&self, url: &str) {
        let Some(jobs) = self.jobs.as_ref() else {
            return;
        };
        let Ok(parsed) = url::Url::parse(url) else {
            return;
        };
        let Some(host) = parsed.host_str() else {
            return;
        };
        let target = ProxyTarget::new(parsed.scheme(), host, parsed.port());
        let mut st = lock(&self.shared);
        enqueue(&mut st, jobs, target.cache_key(), &target);
    }

    fn decide(&self, target: &ProxyTarget) -> ProxyChoice {
        let Some(jobs) = self.jobs.as_ref() else {
            // 没有自动来源（或解析线程起不来）：固定代理 / 直连，纯计算
            let (route, choice) = self.plan.fallback(target);
            let mut st = lock(&self.shared);
            note_decision(&mut st, &self.plan, route, &choice, target, false);
            return choice;
        };
        let key = target.cache_key();
        let now = (self.clock)();
        let mut st = lock(&self.shared);
        if let Some(entry) = st.cache.get(&key) {
            let choice = entry.choice.clone();
            if entry.expires_at <= now {
                // 过期：先用旧值，后台刷新
                enqueue(&mut st, jobs, key, target);
            }
            return choice;
        }
        if all_auto_blocked(&self.plan, &st, now) {
            let (route, choice) = self.plan.fallback(target);
            let expires_at = fallback_expiry(&self.plan, &st, now);
            insert_entry(
                &mut st,
                key,
                CacheEntry {
                    choice: choice.clone(),
                    expires_at,
                },
                now,
            );
            note_decision(&mut st, &self.plan, route, &choice, target, false);
            return choice;
        }
        if !enqueue(&mut st, jobs, key.clone(), target) {
            // 解析线程已经不在（发送失败）：没人会落结果，等也白等（NEW-integ-shell-perf-02）
            let choice = fall_back_for_now(&mut st, &self.plan, key, target, now);
            tracing::warn!(
                "[net] 跟随系统代理：解析线程已退出，{} 这次按 {} 出网",
                target.cache_key(),
                choice.label()
            );
            return choice;
        }
        if !worth_waiting(&self.plan, &st) {
            // 自动来源都失败过、这次只是退避到期重试：重试交后台，回调不等，照旧按回落口径走
            return fall_back_for_now(&mut st, &self.plan, key, target, now);
        }
        let (mut st, outcome) = self.wait_for(st, &key);
        match outcome {
            Ok(choice) => choice,
            Err(waited) => {
                let choice = fall_back_for_now(&mut st, &self.plan, key, target, now);
                if waited {
                    tracing::warn!(
                        "[net] 跟随系统代理：{} 的自动代理解析 {} ms 内没有结果，这次先按 {} 出网；\
                         解析线程追上之前，新地址不再等",
                        target.cache_key(),
                        self.budget.as_millis(),
                        choice.label()
                    );
                } else {
                    tracing::debug!(
                        "[net] 跟随系统代理：本轮等待预算已用完，{} 这次直接按 {} 出网",
                        target.cache_key(),
                        choice.label()
                    );
                }
                choice
            }
        }
    }

    /// 未命中且值得等：等解析线程落 `key`，只等到本轮共同的截止时刻（[`State::wait_deadline`]；还没有就由
    /// 这次定下：此刻 + 预算）。等到了返回 `Ok(选择)`；截止时刻已过返回 `Err(这次是否真等过)`——一进来就已
    /// 过期（前面的回调已把本轮预算用完）时一刻也不等，返回 `Err(false)`。状态锁原样交回。
    fn wait_for<'a>(
        &self,
        mut st: MutexGuard<'a, State>,
        key: &str,
    ) -> (MutexGuard<'a, State>, Result<ProxyChoice, bool>) {
        let deadline = match st.wait_deadline {
            Some(at) => at,
            None => {
                let at = Instant::now() + self.budget;
                st.wait_deadline = Some(at);
                at
            }
        };
        let mut waited = false;
        loop {
            if let Some(entry) = st.cache.get(key) {
                let choice = entry.choice.clone();
                return (st, Ok(choice));
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return (st, Err(waited));
            }
            waited = true;
            st = self
                .shared
                .done
                .wait_timeout(st, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

/// 这一次不等解析结果：按回落口径走，并记一条立即过期的临时条目——之后同一地址的请求直接用它、不再等，
/// 解析线程落了结果就覆盖。
fn fall_back_for_now(
    st: &mut State,
    plan: &SystemProxyPlan,
    key: String,
    target: &ProxyTarget,
    now: i64,
) -> ProxyChoice {
    let (_, choice) = plan.fallback(target);
    insert_entry(
        st,
        key,
        CacheEntry {
            choice: choice.clone(),
            expires_at: now,
        },
        now,
    );
    choice
}

/// 值不值得让回调等解析线程（NEW-integ-01）：计划里有**还没失败过**的自动来源（首次 WPAD 探测 / PAC 下载，
/// 或上次成功、已知可用）才等。自动来源都失败过、这次只是退避到期重试时不等——重试多半还是失败（WPAD
/// 探测不到要等 DHCP / DNS 超时），回落又正是这段时间一直在用的口径。
fn worth_waiting(plan: &SystemProxyPlan, st: &State) -> bool {
    (plan.auto_detect && st.wpad.failures == 0) || (plan.pac_url.is_some() && st.pac.failures == 0)
}

/// 排一次解析：同键已在队里就不排。返回这个键此刻是否在解析队列里（新排进去或本来就在）；线程已退出
/// （发送失败）时撤回登记并返回 `false`。
fn enqueue(st: &mut State, jobs: &mpsc::Sender<Job>, key: String, target: &ProxyTarget) -> bool {
    if !st.pending.insert(key.clone()) {
        return true;
    }
    let job = Job {
        key,
        target: target.clone(),
    };
    if let Err(mpsc::SendError(job)) = jobs.send(job) {
        st.pending.remove(&job.key);
        return false;
    }
    true
}

fn insert_entry(st: &mut State, key: String, entry: CacheEntry, now: i64) {
    if st.cache.len() >= CACHE_MAX && !st.cache.contains_key(&key) {
        st.cache.retain(|_, e| e.expires_at > now);
        if st.cache.len() >= CACHE_MAX {
            st.cache.clear();
        }
    }
    st.cache.insert(key, entry);
}

/// 计划里的自动来源此刻全在退避期内。
fn all_auto_blocked(plan: &SystemProxyPlan, st: &State, now: i64) -> bool {
    (!plan.auto_detect || st.wpad.blocked(now)) && (plan.pac_url.is_none() || st.pac.blocked(now))
}

/// 回落结果缓存到何时：`now + FALLBACK_TTL_MS` 与各自动来源重试时刻中最早的一个。
fn fallback_expiry(plan: &SystemProxyPlan, st: &State, now: i64) -> i64 {
    let mut at = now.saturating_add(FALLBACK_TTL_MS);
    if plan.auto_detect && st.wpad.failures > 0 {
        at = at.min(st.wpad.retry_at_ms);
    }
    if plan.pac_url.is_some() && st.pac.failures > 0 {
        at = at.min(st.pac.retry_at_ms);
    }
    at.max(now)
}

fn source_label(source: &AutoProxySource) -> &'static str {
    match source {
        AutoProxySource::Wpad => "自动检测（WPAD）",
        AutoProxySource::Pac(_) => "设置脚本（PAC）",
    }
}

fn route_label(route: SystemProxyRoute) -> &'static str {
    match route {
        SystemProxyRoute::Wpad => "自动检测（WPAD）",
        SystemProxyRoute::Pac => "设置脚本（PAC）",
        SystemProxyRoute::Fixed => "固定代理规则",
        SystemProxyRoute::Direct => "直连（无可用来源）",
    }
}

/// 诊断摘要（`environment.txt` 的 `proxyRoute`）：`system route=pac proxy=PROXY p:3128 target=https://h
/// plan=… wpad=fail×2(12180)`。
fn describe(
    plan: &SystemProxyPlan,
    st: &State,
    route: SystemProxyRoute,
    choice: &ProxyChoice,
    target: &ProxyTarget,
) -> String {
    let mut text = format!(
        "system route={} proxy={} target={} plan={}",
        route.as_str(),
        choice.label(),
        target.cache_key(),
        plan.summary()
    );
    for (name, backoff) in [("wpad", &st.wpad), ("pac", &st.pac)] {
        if backoff.failures > 0 {
            let _ = write!(
                text,
                " {name}=fail×{}({})",
                backoff.failures,
                backoff.last_error.unwrap_or(0)
            );
        }
    }
    text
}

/// 记一次决策：（路由, 选择）与上次报告的不同才写 `[net]` 日志；`refresh` 为真时无论变没变都刷新诊断摘要
/// （解析线程每落一条都刷，退避计数随之更新）。
fn note_decision(
    st: &mut State,
    plan: &SystemProxyPlan,
    route: SystemProxyRoute,
    choice: &ProxyChoice,
    target: &ProxyTarget,
    refresh: bool,
) {
    let changed = st
        .reported
        .as_ref()
        .is_none_or(|(r, c)| *r != route || c != choice);
    if !changed && !refresh {
        return;
    }
    let report = describe(plan, st, route, choice, target);
    if changed {
        tracing::info!(
            "[net] 跟随系统代理：{} → {}（{report}）",
            route_label(route),
            choice.label()
        );
        st.reported = Some((route, choice.clone()));
    }
    super::set_proxy_route_report(report);
}

fn spawn_worker<F, B>(
    plan: SystemProxyPlan,
    backend: F,
    shared: Arc<Shared>,
    clock: Clock,
) -> Option<mpsc::Sender<Job>>
where
    F: FnOnce() -> B + Send + 'static,
    B: AutoProxyBackend + 'static,
{
    let (tx, rx) = mpsc::channel::<Job>();
    let spawned = std::thread::Builder::new()
        .name("hm-proxy-resolve".to_string())
        .spawn(move || {
            let mut backend = backend();
            while let Ok(job) = rx.recv() {
                resolve_job(&plan, &mut backend, &shared, &clock, &job);
            }
        });
    match spawned {
        Ok(_) => Some(tx),
        Err(e) => {
            tracing::warn!("[net] 起代理解析线程失败，「跟随系统」这次只用固定代理 / 直连：{e}");
            None
        }
    }
}

/// 解析线程处理一项：按 WPAD → PAC 试自动来源（退避中的跳过），第一个成功的说了算；全不行按回落口径。
/// 调后端时不持锁。
fn resolve_job<B: AutoProxyBackend>(
    plan: &SystemProxyPlan,
    backend: &mut B,
    shared: &Shared,
    clock: &Clock,
    job: &Job,
) {
    let started = clock();
    let (wpad_open, pac_open) = {
        let st = lock(shared);
        (!st.wpad.blocked(started), !st.pac.blocked(started))
    };
    let query_url = job.target.query_url();
    let mut outcomes: Vec<(AutoProxySource, Option<u32>)> = Vec::new();
    let mut decided: Option<(SystemProxyRoute, ProxyChoice)> = None;
    for source in plan.auto_sources() {
        let (open, route) = match source {
            AutoProxySource::Wpad => (wpad_open, SystemProxyRoute::Wpad),
            AutoProxySource::Pac(_) => (pac_open, SystemProxyRoute::Pac),
        };
        if !open {
            continue;
        }
        match backend.resolve(&source, &query_url) {
            Ok(answer) => {
                decided = Some((route, answer.choice_for(&job.target)));
                outcomes.push((source, None));
                break;
            }
            Err(failure) => outcomes.push((source, Some(failure.code))),
        }
    }
    let now = clock();
    let mut st = lock(shared);
    for (source, failure) in &outcomes {
        let backoff = match source {
            AutoProxySource::Wpad => &mut st.wpad,
            AutoProxySource::Pac(_) => &mut st.pac,
        };
        match failure {
            None => {
                if backoff.failures > 0 {
                    tracing::info!("[net] 跟随系统代理：{}恢复可用", source_label(source));
                }
                backoff.record_success();
            }
            Some(code) => {
                let delay = backoff.record_failure(now, *code);
                tracing::warn!(
                    "[net] 跟随系统代理：{}不可用（WinHTTP {code}，{}），{} 秒后再试",
                    source_label(source),
                    winhttp_error_label(*code),
                    delay / 1000
                );
            }
        }
    }
    let (route, choice, expires_at) = match decided {
        Some((route, choice)) => (route, choice, now.saturating_add(CACHE_TTL_MS)),
        None => {
            let (route, choice) = plan.fallback(&job.target);
            (route, choice, fallback_expiry(plan, &st, now))
        }
    };
    insert_entry(
        &mut st,
        job.key.clone(),
        CacheEntry {
            choice: choice.clone(),
            expires_at,
        },
        now,
    );
    st.pending.remove(&job.key);
    if st.pending.is_empty() {
        // 追上了：下一轮未命中重新有一个等待预算（NEW-integ-01）
        st.wait_deadline = None;
    }
    note_decision(&mut st, plan, route, &choice, &job.target, true);
    drop(st);
    shared.done.notify_all();
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_data::net::system_proxy::{
        IeProxyConfig, WINHTTP_ERROR_AUTODETECTION_FAILED, WINHTTP_ERROR_UNABLE_TO_DOWNLOAD_SCRIPT,
    };
    use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

    type Script =
        Box<dyn FnMut(&AutoProxySource, &str) -> Result<AutoProxyAnswer, AutoProxyFailure> + Send>;

    /// 脚本化后端：每次解析调一次闭包。
    struct Scripted(Script);

    impl AutoProxyBackend for Scripted {
        fn resolve(
            &mut self,
            source: &AutoProxySource,
            query_url: &str,
        ) -> Result<AutoProxyAnswer, AutoProxyFailure> {
            (self.0)(source, query_url)
        }
    }

    /// 不该被调到的后端（没有自动来源时不起线程）。
    fn never() -> Script {
        Box::new(
            |_: &AutoProxySource, _: &str| -> Result<AutoProxyAnswer, AutoProxyFailure> {
                panic!("没有自动来源不该调后端")
            },
        )
    }

    fn named(proxy: &str) -> AutoProxyAnswer {
        AutoProxyAnswer {
            direct: false,
            proxy: Some(proxy.to_string()),
            bypass: None,
        }
    }

    fn plan(auto_detect: bool, pac: Option<&str>, fixed: Option<&str>) -> SystemProxyPlan {
        SystemProxyPlan::from_ie(&IeProxyConfig {
            auto_detect,
            auto_config_url: pac.map(str::to_string),
            proxy: fixed.map(str::to_string),
            proxy_bypass: Some("<local>;*.corp".to_string()),
        })
    }

    /// 可拨的时钟。
    fn manual_clock() -> (Arc<AtomicI64>, Clock) {
        let now = Arc::new(AtomicI64::new(1_000));
        let read = Arc::clone(&now);
        (now, Arc::new(move || read.load(Ordering::SeqCst)))
    }

    fn resolver(
        plan: SystemProxyPlan,
        clock: Clock,
        budget: Duration,
        script: Script,
    ) -> Arc<SystemProxyResolver> {
        SystemProxyResolver::with_clock(plan, move || Scripted(script), clock, budget)
    }

    /// 轮询直到 `cond` 成立（最多 5 s）。
    fn wait_until(cond: impl Fn() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if cond() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        cond()
    }

    const API: (&str, &str) = ("https", "api.hearthstonejson.com");

    #[test]
    fn pac_answers_are_used_per_address_and_cached() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (_, clock) = manual_clock();
        let r = resolver(
            plan(
                false,
                Some("http://pac.corp/proxy.pac"),
                Some("10.0.0.1:8080"),
            ),
            clock,
            Duration::from_secs(5),
            Box::new(move |source: &AutoProxySource, url: &str| {
                seen.fetch_add(1, Ordering::SeqCst);
                assert_eq!(
                    source,
                    &AutoProxySource::Pac("http://pac.corp/proxy.pac".to_string())
                );
                Ok(if url.starts_with("https://cdn.") {
                    AutoProxyAnswer {
                        direct: true,
                        ..AutoProxyAnswer::default()
                    }
                } else {
                    named("PROXY p.corp:3128; DIRECT")
                })
            }),
        );
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://p.corp:3128"),
            "PAC 成功就以脚本结果为准，不看固定代理"
        );
        assert_eq!(
            r.proxy_for("https", "cdn.example", None),
            None,
            "脚本对这个地址给 DIRECT 就直连"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://p.corp:3128")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 2, "同一 scheme + host 走缓存");
        assert_eq!(
            r.proxy_for("http", API.1, None).as_deref(),
            Some("http://p.corp:3128")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 3, "换协议另算一键");
    }

    #[test]
    fn local_addresses_never_ask_the_script() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (_, clock) = manual_clock();
        let r = resolver(
            plan(true, None, None),
            clock,
            Duration::from_secs(5),
            Box::new(move |_: &AutoProxySource, _: &str| {
                seen.fetch_add(1, Ordering::SeqCst);
                Ok(named("p:80"))
            }),
        );
        for host in ["localhost", "127.0.0.1", "[::1]", "169.254.3.4"] {
            assert_eq!(r.proxy_for("http", host, Some(4455)), None, "{host}");
        }
        assert_eq!(r.proxy_for("ws", "example.com", None), None);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn wpad_failure_backs_off_and_pac_takes_over() {
        let wpad_calls = Arc::new(AtomicUsize::new(0));
        let pac_calls = Arc::new(AtomicUsize::new(0));
        let (w, p) = (Arc::clone(&wpad_calls), Arc::clone(&pac_calls));
        let (now, clock) = manual_clock();
        let r = resolver(
            plan(true, Some("http://pac/x.pac"), None),
            clock,
            Duration::from_secs(5),
            Box::new(move |source: &AutoProxySource, _: &str| match source {
                AutoProxySource::Wpad => {
                    w.fetch_add(1, Ordering::SeqCst);
                    Err(AutoProxyFailure {
                        code: WINHTTP_ERROR_AUTODETECTION_FAILED,
                    })
                }
                AutoProxySource::Pac(_) => {
                    p.fetch_add(1, Ordering::SeqCst);
                    Ok(named("pacproxy:8080"))
                }
            }),
        );
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://pacproxy:8080"),
            "WPAD 探测不到 → 同一次里接着试 PAC"
        );
        assert_eq!(
            (
                wpad_calls.load(Ordering::SeqCst),
                pac_calls.load(Ordering::SeqCst)
            ),
            (1, 1)
        );
        assert_eq!(
            r.proxy_for("https", "static.firestoneapp.com", None)
                .as_deref(),
            Some("http://pacproxy:8080")
        );
        assert_eq!(
            wpad_calls.load(Ordering::SeqCst),
            1,
            "WPAD 退避期内不再探测，直接走 PAC"
        );
        assert_eq!(pac_calls.load(Ordering::SeqCst), 2);
        // 退避期过了（30 s）再探一次 WPAD
        now.fetch_add(30_001, Ordering::SeqCst);
        let _ = r.proxy_for("https", "webapi.blizzard.cn", None);
        assert_eq!(wpad_calls.load(Ordering::SeqCst), 2);
        let st = lock(&r.shared);
        assert_eq!(st.wpad.failures, 2, "WPAD 连续失败计数");
        assert_eq!(st.pac.failures, 0);
    }

    /// 诊断摘要写明路由、代理、目标、计划与各自动来源的失败计数（真机排查看 environment.txt 的 proxyRoute）。
    #[test]
    fn diagnostics_name_the_route_and_failures() {
        let plan = plan(true, Some("http://pac/x.pac?t=1"), Some("10.0.0.1:8080"));
        let mut st = State::default();
        st.wpad
            .record_failure(0, WINHTTP_ERROR_AUTODETECTION_FAILED);
        st.wpad
            .record_failure(1, WINHTTP_ERROR_AUTODETECTION_FAILED);
        let target = ProxyTarget::new("https", "api.hearthstonejson.com", None);
        let (route, choice) = plan.fallback(&target);
        assert_eq!(
            describe(&plan, &st, route, &choice, &target),
            "system route=fixed proxy=PROXY 10.0.0.1:8080 target=https://api.hearthstonejson.com \
             plan=wpad+pac(http://pac/x.pac)+fixed(http://10.0.0.1:8080) wpad=fail×2(12180)"
        );
        let pac = describe(
            &plan,
            &State::default(),
            SystemProxyRoute::Pac,
            &ProxyChoice::Direct,
            &target,
        );
        assert!(pac.starts_with("system route=pac proxy=DIRECT "), "{pac}");
        assert!(!pac.contains("fail"), "{pac}");
    }

    #[test]
    fn script_failure_falls_back_to_the_fixed_proxy_and_stops_retrying() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (now, clock) = manual_clock();
        let r = resolver(
            plan(
                false,
                Some("http://unreachable/p.pac"),
                Some("127.0.0.1:7890"),
            ),
            clock,
            Duration::from_secs(5),
            Box::new(move |_: &AutoProxySource, _: &str| {
                seen.fetch_add(1, Ordering::SeqCst);
                Err(AutoProxyFailure {
                    code: WINHTTP_ERROR_UNABLE_TO_DOWNLOAD_SCRIPT,
                })
            }),
        );
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://127.0.0.1:7890"),
            "PAC 下载失败 → 回落固定代理"
        );
        assert_eq!(
            r.proxy_for("https", "wiki.corp", None),
            None,
            "回落固定代理时照样过绕过表"
        );
        assert_eq!(
            r.proxy_for("https", "other.example", None).as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "退避期内不再调 WinHTTP，新主机直接回落"
        );
        // 回落结果只缓存到重试时刻：过了 30 s 再请求，先用旧值、后台重试一次
        now.fetch_add(30_001, Ordering::SeqCst);
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://127.0.0.1:7890")
        );
        assert!(wait_until(|| calls.load(Ordering::SeqCst) == 2));
    }

    #[test]
    fn expired_entries_are_served_stale_and_refreshed_in_the_background() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (now, clock) = manual_clock();
        let r = resolver(
            plan(false, Some("http://pac/x.pac"), None),
            clock,
            Duration::from_secs(5),
            Box::new(move |_: &AutoProxySource, _: &str| {
                let n = seen.fetch_add(1, Ordering::SeqCst);
                Ok(named(if n == 0 { "old:80" } else { "new:80" }))
            }),
        );
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://old:80")
        );
        now.fetch_add(CACHE_TTL_MS + 1, Ordering::SeqCst);
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://old:80"),
            "过期先用旧值，不等"
        );
        assert!(wait_until(
            || r.proxy_for(API.0, API.1, None).as_deref() == Some("http://new:80")
        ));
        assert_eq!(calls.load(Ordering::SeqCst), 2, "后台只刷新一次");
    }

    #[test]
    fn slow_resolution_is_bounded_by_the_budget_and_not_waited_twice() {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (_, clock) = manual_clock();
        let r = resolver(
            plan(true, None, Some("10.0.0.1:8080")),
            clock,
            Duration::from_millis(500),
            Box::new(move |_: &AutoProxySource, _: &str| {
                seen.fetch_add(1, Ordering::SeqCst);
                // 模拟卡住的 WPAD 探测：等测试放行
                let _ = release_rx
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .recv_timeout(Duration::from_secs(10));
                Ok(named("wpadproxy:3128"))
            }),
        );
        let started = Instant::now();
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://10.0.0.1:8080"),
            "等不到先按回落口径（固定代理）"
        );
        assert!(started.elapsed() < Duration::from_secs(3), "只等预算那么久");
        let second = Instant::now();
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://10.0.0.1:8080")
        );
        assert!(
            second.elapsed() < Duration::from_millis(400),
            "同一地址第二次不再等预算（临时条目）"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1, "在途的不重复排");
        release_tx.send(()).expect("放行");
        assert!(wait_until(
            || r.proxy_for(API.0, API.1, None).as_deref() == Some("http://wpadproxy:3128")
        ));
    }

    /// NEW-integ-01：首次 WPAD 探测卡住时，一轮里 N 个新主机未命中合计只等一个预算，不按主机各等一次。
    ///
    /// 按生产的真实形态串行调用：reqwest 阻塞客户端的代理回调全跑在它唯一的运行时线程上，启动期卡库 / 卡图 /
    /// 云统计 / 官网 / 更新检查这些主机是一个接一个进回调的。改前每个新主机各等满预算，8 个主机叠成 8 个预算。
    #[test]
    fn misses_during_a_stuck_probe_share_one_wait_budget() {
        const HOSTS: u32 = 8;
        let budget = Duration::from_millis(500);
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (_, clock) = manual_clock();
        let r = resolver(
            plan(true, None, Some("10.0.0.1:8080")),
            clock,
            budget,
            Box::new(move |_: &AutoProxySource, _: &str| {
                // 只有第一次探测卡住（等测试放行），之后的解析立即有结果
                if seen.fetch_add(1, Ordering::SeqCst) == 0 {
                    let _ = release_rx
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .recv_timeout(Duration::from_secs(10));
                }
                Ok(named("wpadproxy:3128"))
            }),
        );
        let started = Instant::now();
        for i in 0..HOSTS {
            assert_eq!(
                r.proxy_for("https", &format!("h{i}.example"), None)
                    .as_deref(),
                Some("http://10.0.0.1:8080"),
                "第 {i} 个新主机：等不到先按回落口径（固定代理）"
            );
        }
        let total = started.elapsed();
        assert!(
            total < budget * 2,
            "{HOSTS} 个新主机合计只等一个预算（{budget:?}），实际 {total:?}；按主机各等会是 {:?}",
            budget * HOSTS
        );
        assert_eq!(
            calls.load(Ordering::SeqCst),
            1,
            "解析线程还卡在第一次探测上"
        );
        assert_eq!(
            lock(&r.shared).pending.len(),
            HOSTS as usize,
            "没等的新主机照样排进了解析队列"
        );
        // 放行：解析线程逐个落结果、把队列清空 → 预算重置，临时条目被真实结果覆盖
        release_tx.send(()).expect("放行");
        assert!(wait_until(|| {
            let st = lock(&r.shared);
            st.pending.is_empty() && st.wait_deadline.is_none()
        }));
        assert_eq!(
            r.proxy_for("https", "h7.example", None).as_deref(),
            Some("http://wpadproxy:3128"),
            "临时条目已被解析结果覆盖"
        );
        // 下一轮的新主机重新有预算：解析线程已追上，这次等得到真实结果
        assert_eq!(
            r.proxy_for("https", "late.example", None).as_deref(),
            Some("http://wpadproxy:3128")
        );
    }

    /// NEW-integ-01：自动来源都失败过、这次只是退避到期重试时，新主机不等重试结果（重试交后台）。
    #[test]
    fn retries_of_failed_sources_do_not_hold_the_request() {
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let release_rx = Mutex::new(release_rx);
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (now, clock) = manual_clock();
        let r = resolver(
            plan(true, None, Some("10.0.0.1:8080")),
            clock,
            Duration::from_secs(5),
            Box::new(move |_: &AutoProxySource, _: &str| {
                // 首次探测立即失败；退避到期后的重试卡住（WPAD 探测不到要等 DHCP / DNS 超时）
                if seen.fetch_add(1, Ordering::SeqCst) > 0 {
                    let _ = release_rx
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .recv_timeout(Duration::from_secs(10));
                }
                Err(AutoProxyFailure {
                    code: WINHTTP_ERROR_AUTODETECTION_FAILED,
                })
            }),
        );
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://10.0.0.1:8080"),
            "首次探测失败 → 回落固定代理"
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        now.fetch_add(30_001, Ordering::SeqCst);
        let started = Instant::now();
        assert_eq!(
            r.proxy_for("https", "static.firestoneapp.com", None)
                .as_deref(),
            Some("http://10.0.0.1:8080")
        );
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "重试不占用请求线程（预算 5 s），实际 {:?}",
            started.elapsed()
        );
        assert!(
            wait_until(|| calls.load(Ordering::SeqCst) == 2),
            "重试照样排进了解析线程"
        );
        release_tx.send(()).expect("放行");
        assert!(wait_until(|| lock(&r.shared).pending.is_empty()));
    }

    /// NEW-integ-shell-perf-02：解析线程已经不在（发送失败）时，新主机不再白等预算。
    #[test]
    fn a_gone_worker_is_not_waited_for() {
        let (tx, rx) = mpsc::channel::<Job>();
        drop(rx);
        let (_, clock) = manual_clock();
        let r = SystemProxyResolver {
            plan: plan(true, None, Some("10.0.0.1:8080")),
            shared: Arc::new(Shared::default()),
            jobs: Some(tx),
            clock,
            budget: Duration::from_secs(5),
        };
        let started = Instant::now();
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://10.0.0.1:8080")
        );
        assert!(
            started.elapsed() < Duration::from_secs(1),
            "发送失败就直接回落（预算 5 s），实际 {:?}",
            started.elapsed()
        );
        assert!(lock(&r.shared).pending.is_empty(), "撤回了排队登记");
    }

    #[test]
    fn fixed_only_plans_need_no_worker() {
        let (_, clock) = manual_clock();
        let r = resolver(
            plan(false, None, Some("http=a:80;https=b:8443")),
            clock,
            Duration::from_secs(5),
            never(),
        );
        assert!(r.jobs.is_none(), "没有自动来源不起线程");
        assert_eq!(
            r.proxy_for("https", "example.com", None).as_deref(),
            Some("http://b:8443")
        );
        assert_eq!(
            r.proxy_for("http", "example.com", None).as_deref(),
            Some("http://a:80")
        );
        assert_eq!(r.proxy_for("https", "intranet", None), None, "<local>");
        let direct = resolver(
            plan(false, None, None),
            manual_clock().1,
            Duration::from_secs(5),
            never(),
        );
        assert_eq!(direct.proxy_for("https", "example.com", None), None);
    }

    #[test]
    fn prewarm_resolves_before_the_first_request() {
        let calls = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&calls);
        let (_, clock) = manual_clock();
        let r = resolver(
            plan(false, Some("http://pac/x.pac"), None),
            clock,
            Duration::from_secs(5),
            Box::new(move |_: &AutoProxySource, url: &str| {
                seen.fetch_add(1, Ordering::SeqCst);
                assert_eq!(url, "https://api.hearthstonejson.com/");
                Ok(named("p:80"))
            }),
        );
        r.prewarm(hm_data::net::sources::DEFAULT_CARDS_API_BASE);
        assert!(wait_until(|| calls.load(Ordering::SeqCst) == 1));
        assert!(wait_until(|| lock(&r.shared).pending.is_empty()));
        assert_eq!(
            r.proxy_for(API.0, API.1, None).as_deref(),
            Some("http://p:80")
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1, "预热过的直接命中缓存");
    }

    #[test]
    fn worker_exits_when_the_resolver_is_dropped() {
        let (_, clock) = manual_clock();
        let r = resolver(
            plan(false, Some("http://pac/x.pac"), None),
            clock,
            Duration::from_secs(5),
            Box::new(|_: &AutoProxySource, _: &str| Ok(named("p:80"))),
        );
        let shared = Arc::clone(&r.shared);
        let _ = r.proxy_for(API.0, API.1, None);
        drop(r);
        // 线程持有的是共享状态：发送端关闭后线程退出、放掉它的那份 Arc
        assert!(wait_until(|| Arc::strong_count(&shared) == 1));
    }
}
