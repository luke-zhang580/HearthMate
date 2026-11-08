//! 回放请求闸：`get-match-replay` 的同键合并 + 全局限并发 + 无人等待不开工。
//!
//! 回放单次就可能解压 + 重放上百 MiB：同一（战绩键, 界面语言, 卡库修订号）的请求合并成一次计算。
//! 全局同时执行不超过 [`REPLAY_MAX_CONCURRENT`](crate::replay_gate::REPLAY_MAX_CONCURRENT)，执行及等待合计不超过 [`REPLAY_MAX_FLIGHTS`](crate::replay_gate::REPLAY_MAX_FLIGHTS)；
//! 排到时已无人等待就不开工。
//!
//! 闸挂在 `AppContext` 上，所以单独做成顶层**叶子模块**（自 `ipc/replay.rs` 挪出）：放在 `ipc` 里会给
//! context 加一条 context → ipc 边，几乎所有模块都依赖 context，ipc 可达的模块随即全部成环
//! （`cargo xtask mod-cycles`）。本模块只用 std / tokio / serde / hm-core 的类型（领跑与阻塞体经
//! `tauri::async_runtime` 起任务），不引用本 crate 的任何模块；命令体与回包序列化（`SharedReply`）
//! 仍在 `ipc/replay.rs`。

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use hm_contract::ipc::{IpcReply, MatchReplayReply};
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};

/// 同时在跑的回放业务体上限（全局）：单次回放解压 + 重放峰值可达数百 MiB，多了排队而不是一起上。
pub(crate) const REPLAY_MAX_CONCURRENT: usize = 2;
/// 不同键的在途总数：2 路执行、至多 6 路等待；同键订阅不额外占位。
pub(crate) const REPLAY_MAX_FLIGHTS: usize = 8;

/// `get-match-replay` 的合并键：影响回包的全部入参——战绩键（`validate::parse_match_key` 规整后原样）
/// 与界面语言（文字战报的模板来源）、实际用于重放的卡库快照修订号。
pub(crate) type ReplayKey = (String, String, u64);

/// `get-match-replay` 用的闸（挂在 `AppContext` 上，经 `AppContext::replay_gate` 取）。
pub(crate) type MatchReplayGate = ReplayGate<ReplayKey, IpcReply<MatchReplayReply>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReplayGateError {
    Busy,
    Failed,
}

/// 准入繁忙与计算异常分开；业务错误仍在 `T` 自己的形状里。
type Outcome<T> = Result<Arc<T>, ReplayGateError>;

/// 一路在途计算的发布端（在途表与领跑任务各持一份）。
type FlightTx<T> = Arc<watch::Sender<Option<Outcome<T>>>>;

/// 只含计数的诊断快照，不携带合并键、语言或回放内容。
/// 当前值分别采样，不是事务快照；高水位与累计值保留到上下文销毁。
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReplayGateStats {
    max_concurrent: usize,
    max_flights: usize,
    in_flight: usize,
    waiters: usize,
    active: usize,
    peak_active: usize,
    peak_in_flight: usize,
    admitted: u64,
    coalesced: u64,
    busy: u64,
    started: u64,
    finished: u64,
    panicked: u64,
    abandoned: u64,
}

#[derive(Default)]
struct Counters {
    active: AtomicUsize,
    peak_active: AtomicUsize,
    peak_in_flight: AtomicUsize,
    admitted: AtomicU64,
    coalesced: AtomicU64,
    busy: AtomicU64,
    started: AtomicU64,
    finished: AtomicU64,
    panicked: AtomicU64,
    abandoned: AtomicU64,
}

/// 计数与许可一起活到阻塞体结束；panic 也先撤执行计数、再释放许可。
struct ActiveJob<'a> {
    counters: &'a Counters,
    _permit: OwnedSemaphorePermit,
}

impl<'a> ActiveJob<'a> {
    fn begin(counters: &'a Counters, permit: OwnedSemaphorePermit) -> Self {
        counters.started.fetch_add(1, Relaxed);
        let active = counters.active.fetch_add(1, Relaxed) + 1;
        counters.peak_active.fetch_max(active, Relaxed);
        Self {
            counters,
            _permit: permit,
        }
    }
}

impl Drop for ActiveJob<'_> {
    fn drop(&mut self) {
        self.counters.active.fetch_sub(1, Relaxed);
        // finished 包括业务错误回包与 panic，不冒充业务成功数。
        self.counters.finished.fetch_add(1, Relaxed);
        if std::thread::panicking() {
            self.counters.panicked.fetch_add(1, Relaxed);
        }
    }
}

/// 回放请求闸：同键合并 + 全局限并发 + 无人等待不开工。
///
/// - **合并**：在途表按键记一路计算（`watch` 通道）；同键后到的请求订阅同一路、等同一个结果
///   （`Arc` 共享）。计算结束即出表——闸不缓存结果（界面侧自有 LRU），之后同键再来另起一路。
/// - **限流**：每路计算由一个分离的异步任务领跑：先**异步**排队拿许可（排队不占阻塞线程），拿到后
///   许可随闭包移进 `spawn_blocking`、持有到业务体结束——调用方中途丢弃 future 也不会提前放许可，
///   实际并发不超上限。
/// - **取消**：排到许可时这一路若已没有任何等待者（调用方 future 全被丢弃），出表、放许可、不开工。
///   业务体一旦开工就跑完（阻塞体不可中断），结果没人要就丢掉。
pub(crate) struct ReplayGate<K, T> {
    inner: Arc<GateInner<K, T>>,
}

struct GateInner<K, T> {
    permits: Arc<Semaphore>,
    max_concurrent: usize,
    counters: Counters,
    /// 在途表。**叶子锁**：持锁只做查 / 插 / 删、订阅与发布，不取别的锁、不做 IO、不跨 `await`。
    flights: Mutex<HashMap<K, FlightTx<T>>>,
}

impl<K, T> GateInner<K, T> {
    fn lock(&self) -> MutexGuard<'_, HashMap<K, FlightTx<T>>> {
        self.flights.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<K, T> Clone for ReplayGate<K, T> {
    fn clone(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }
}

impl<K, T> std::fmt::Debug for ReplayGate<K, T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplayGate")
            .field("in_flight", &self.inner.lock().len())
            .field("free_permits", &self.inner.permits.available_permits())
            .finish()
    }
}

impl<K, T> ReplayGate<K, T>
where
    K: Eq + Hash + Clone + Send + Sync + 'static,
    T: Send + Sync + 'static,
{
    /// 新闸：同时在跑的业务体至多 `max_concurrent` 个（至少 1）。
    pub(crate) fn new(max_concurrent: usize) -> Self {
        let max_concurrent = max_concurrent.max(1);
        Self {
            inner: Arc::new(GateInner {
                permits: Arc::new(Semaphore::new(max_concurrent)),
                max_concurrent,
                counters: Counters::default(),
                flights: Mutex::new(HashMap::new()),
            }),
        }
    }

    /// 按 `key` 算一次 `body`（阻塞体，在阻塞线程池里跑）：同键在途就等那一路的结果，否则另起一路。
    ///
    /// 返回的 `Arc` 与同路其他调用方共享。不同键已满时立即返回 `Busy`，不创建等待任务。
    /// `Failed` 在业务体 panic / 计算任务异常退出时出现，
    /// 同路的等待者都拿到它；在途表随即清掉这一路，下次同键请求重新开工。
    pub(crate) async fn run(
        &self,
        key: K,
        body: impl FnOnce() -> T + Send + 'static,
    ) -> Outcome<T> {
        let (mut rx, lead) = {
            let mut flights = self.inner.lock();
            if let Some(tx) = flights.get(&key) {
                self.inner.counters.coalesced.fetch_add(1, Relaxed);
                (tx.subscribe(), None)
            } else {
                if flights.len() >= REPLAY_MAX_FLIGHTS {
                    self.inner.counters.busy.fetch_add(1, Relaxed);
                    return Err(ReplayGateError::Busy);
                }
                let (tx, rx) = watch::channel(None);
                let tx = Arc::new(tx);
                flights.insert(key.clone(), Arc::clone(&tx));
                self.inner.counters.admitted.fetch_add(1, Relaxed);
                self.inner
                    .counters
                    .peak_in_flight
                    .fetch_max(flights.len(), Relaxed);
                (rx, Some(tx))
            }
        };
        if let Some(tx) = lead {
            let flight = Flight {
                inner: Arc::clone(&self.inner),
                key,
                tx,
                outcome: None,
            };
            // 分离任务领跑：本调用方被丢弃不影响同路的其他等待者
            tauri::async_runtime::spawn(flight.lead(body));
        }
        let outcome = match rx.wait_for(Option::is_some).await {
            Ok(done) => Option::clone(&done),
            Err(_) => None,
        };
        outcome.unwrap_or(Err(ReplayGateError::Failed))
    }

    /// 与业务 IO 无关的计数采样；不持闸锁序列化，不导出任何请求身份。
    pub(crate) fn stats(&self) -> ReplayGateStats {
        let (in_flight, waiters) = {
            let flights = self.inner.lock();
            (
                flights.len(),
                flights.values().map(|tx| tx.receiver_count()).sum(),
            )
        };
        let c = &self.inner.counters;
        ReplayGateStats {
            max_concurrent: self.inner.max_concurrent,
            max_flights: REPLAY_MAX_FLIGHTS,
            in_flight,
            waiters,
            active: c.active.load(Relaxed),
            peak_active: c.peak_active.load(Relaxed),
            peak_in_flight: c.peak_in_flight.load(Relaxed),
            admitted: c.admitted.load(Relaxed),
            coalesced: c.coalesced.load(Relaxed),
            busy: c.busy.load(Relaxed),
            started: c.started.load(Relaxed),
            finished: c.finished.load(Relaxed),
            panicked: c.panicked.load(Relaxed),
            abandoned: c.abandoned.load(Relaxed),
        }
    }

    /// 在途路数（测试用）。
    #[cfg(test)]
    fn in_flight(&self) -> usize {
        self.inner.lock().len()
    }

    /// 某键在途那一路当前的等待者数（没有在途则 0；测试用）。
    #[cfg(test)]
    fn waiters(&self, key: &K) -> usize {
        self.inner
            .lock()
            .get(key)
            .map_or(0, |tx| tx.receiver_count())
    }
}

/// 一路在途计算的领跑者（分离任务持有）。无论正常收工、panic 还是任务被丢弃，[`Drop`] 都会出表并
/// 发布结果（缺省 `Failed`），等待者不会永远挂着。
struct Flight<K: Eq + Hash, T> {
    inner: Arc<GateInner<K, T>>,
    key: K,
    tx: FlightTx<T>,
    outcome: Option<Outcome<T>>,
}

impl<K, T> Flight<K, T>
where
    K: Eq + Hash + Send + Sync + 'static,
    T: Send + Sync + 'static,
{
    async fn lead(mut self, body: impl FnOnce() -> T + Send + 'static) {
        // 异步排队：排队期间不占阻塞线程。信号量从不关闭；万一失败，按异常收尾（Drop 发布 Err）
        let Ok(permit) = Arc::clone(&self.inner.permits).acquire_owned().await else {
            return;
        };
        if self.abandon_if_unwatched() {
            return;
        }
        let inner = Arc::clone(&self.inner);
        let out = tauri::async_runtime::spawn_blocking(move || {
            // 许可随闭包持有到业务体结束：调用方 future 被丢弃也不提前放许可
            let _active = ActiveJob::begin(&inner.counters, permit);
            body()
        })
        .await;
        self.outcome = Some(out.map(Arc::new).map_err(|e| {
            tracing::error!("[replay] 回放业务体异常退出：{e}");
            ReplayGateError::Failed
        }));
    }

    /// 排到许可时这一路已没有任何等待者：出表并放弃。判定与出表在同一次持表锁内——
    /// 新订阅者也在表锁下加入，不会漏掉刚挂上来的。
    fn abandon_if_unwatched(&self) -> bool {
        let mut flights = self.inner.lock();
        if !self.tx.is_closed() {
            return false;
        }
        self.inner.counters.abandoned.fetch_add(1, Relaxed);
        remove_flight(&mut flights, &self.key, &self.tx);
        true
    }
}

impl<K: Eq + Hash, T> Drop for Flight<K, T> {
    fn drop(&mut self) {
        let mut flights = self.inner.lock();
        remove_flight(&mut flights, &self.key, &self.tx);
        // 出表与发布在同一次持锁内：已订阅的必收到这次结果，之后来的另起一路
        self.tx.send_replace(Some(
            self.outcome.take().unwrap_or(Err(ReplayGateError::Failed)),
        ));
    }
}

/// 表里该键仍是这一路（`Arc` 同址）才删——已出表后同键另起的新一路不能被误删。
fn remove_flight<K: Eq + Hash, T>(
    flights: &mut HashMap<K, FlightTx<T>>,
    key: &K,
    tx: &FlightTx<T>,
) {
    if flights.get(key).is_some_and(|cur| Arc::ptr_eq(cur, tx)) {
        flights.remove(key);
    }
}

/// 回放请求闸（合并 / 限并发 / 取消）。业务体做成可注入的闭包，计数照
/// `test_support::GatedHttp` 的 in_flight / max_in_flight 写法。
#[cfg(test)]
mod tests {
    use super::{ReplayGate, ReplayGateError, ReplayKey};
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};
    use std::time::{Duration, Instant};
    use tokio::sync::mpsc;

    type Gate = ReplayGate<ReplayKey, String>;

    /// 业务体探针：记调用数 / 同时在跑数，开工时报到，闸门打开才收工。
    struct Probe {
        calls: AtomicUsize,
        in_flight: AtomicUsize,
        max_in_flight: AtomicUsize,
        open: Mutex<bool>,
        cv: Condvar,
        entered: mpsc::UnboundedSender<String>,
    }

    impl Probe {
        fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<String>) {
            let (entered, rx) = mpsc::unbounded_channel();
            let probe = Arc::new(Self {
                calls: AtomicUsize::new(0),
                in_flight: AtomicUsize::new(0),
                max_in_flight: AtomicUsize::new(0),
                open: Mutex::new(false),
                cv: Condvar::new(),
                entered,
            });
            (probe, rx)
        }

        /// 一个业务体：报到 → 等闸门 → 收工回 `out:<name>`；`fail` 时以 panic 收尾（模拟阻塞体异常退出）。
        fn body(
            self: &Arc<Self>,
            name: &str,
            fail: bool,
        ) -> impl FnOnce() -> String + Send + 'static {
            let probe = Arc::clone(self);
            let name = name.to_string();
            move || {
                probe.calls.fetch_add(1, SeqCst);
                let now = probe.in_flight.fetch_add(1, SeqCst) + 1;
                probe.max_in_flight.fetch_max(now, SeqCst);
                let _ = probe.entered.send(name.clone());
                probe.wait_open();
                probe.in_flight.fetch_sub(1, SeqCst);
                if fail {
                    panic!("业务体失败（模拟）：{name}");
                }
                format!("out:{name}")
            }
        }

        fn wait_open(&self) {
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
            while !*open {
                let left = deadline.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "闸门 20 s 没开");
                open = self
                    .cv
                    .wait_timeout(open, left)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }

        /// 放行全部（已在等的与之后的）业务体。
        fn open(&self) {
            *self.open.lock().unwrap_or_else(PoisonError::into_inner) = true;
            self.cv.notify_all();
        }
    }

    fn key(record: &str) -> ReplayKey {
        (format!("source:{record}"), "zh-CN".to_string(), 1)
    }

    /// 起一个调用方任务（丢掉它的 JoinHandle = 丢弃调用方 future）。
    fn call(
        gate: &Gate,
        key: ReplayKey,
        body: impl FnOnce() -> String + Send + 'static,
    ) -> tauri::async_runtime::JoinHandle<super::Outcome<String>> {
        let gate = gate.clone();
        // 不用裸 `tokio::spawn`：hm-app 源码守卫（integrations::tests）只许它出现在白名单 async 函数里
        tauri::async_runtime::spawn(async move { gate.run(key, body).await })
    }

    async fn until(what: &str, cond: impl Fn() -> bool) {
        for _ in 0..2000 {
            if cond() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("10 s 内等不到：{what}");
    }

    async fn next_entered(rx: &mut mpsc::UnboundedReceiver<String>) -> String {
        tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("10 s 内没有业务体开工")
            .expect("探针通道不会关")
    }

    async fn assert_none_entered(rx: &mut mpsc::UnboundedReceiver<String>, ms: u64) {
        if let Ok(name) = tokio::time::timeout(Duration::from_millis(ms), rx.recv()).await {
            panic!("不该有业务体开工：{name:?}");
        }
    }

    /// 同键并发 8 个：业务体只跑一次，8 个都拿到同一个结果（同一个 `Arc`，不各克隆一份），结束后出表。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn same_key_requests_share_one_run() {
        let gate = Gate::new(2);
        let (probe, mut entered) = Probe::new();
        let callers: Vec<_> = (0..8)
            .map(|_| call(&gate, key("a"), probe.body("a", false)))
            .collect();
        assert_eq!(next_entered(&mut entered).await, "a");
        until("8 个调用方都挂在同一路上", || {
            gate.waiters(&key("a")) == 8
        })
        .await;
        assert_eq!(gate.in_flight(), 1);
        let stats = gate.stats();
        assert_eq!((stats.in_flight, stats.waiters, stats.active), (1, 8, 1));
        assert_eq!((stats.admitted, stats.coalesced, stats.started), (1, 7, 1));
        probe.open();
        let mut outs = Vec::new();
        for c in callers {
            outs.push(c.await.expect("调用方任务").expect("回放结果"));
        }
        assert_eq!(*outs[0], "out:a");
        assert!(outs.iter().all(|o| Arc::ptr_eq(o, &outs[0])), "同一个 Arc");
        assert_eq!(probe.calls.load(SeqCst), 1, "业务体只跑一次");
        assert_eq!(gate.in_flight(), 0, "收工即出表");
        let stats = gate.stats();
        assert_eq!((stats.in_flight, stats.waiters, stats.active), (0, 0, 0));
        assert_eq!((stats.peak_in_flight, stats.peak_active), (1, 1));
        assert_eq!((stats.finished, stats.panicked, stats.abandoned), (1, 0, 0));
        assert_none_entered(&mut entered, 50).await;
    }

    /// 8 路满载时新键直接 busy，同键仍合并；语言 / 卡库修订号不同各算一路，执行至多 2 路。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn distinct_keys_run_at_most_two_at_a_time() {
        let gate = Gate::new(super::REPLAY_MAX_CONCURRENT);
        let (probe, mut entered) = Probe::new();
        let keys = [
            ("source:a", "zh-CN", 1),
            ("source:a", "en-US", 1),
            ("source:a", "zh-CN", 2),
            ("source:b", "zh-CN", 1),
            ("source:c", "zh-CN", 1),
            ("source:d", "zh-CN", 1),
            ("source:e", "zh-CN", 1),
            ("source:f", "zh-CN", 1),
        ];
        let callers: Vec<_> = keys
            .iter()
            .map(|(record, lang, revision)| {
                let name = format!("{record}/{lang}/{revision}");
                let body = probe.body(&name, false);
                (
                    name,
                    call(
                        &gate,
                        ((*record).to_string(), (*lang).to_string(), *revision),
                        body,
                    ),
                )
            })
            .collect();
        next_entered(&mut entered).await;
        next_entered(&mut entered).await;
        until("8 路已经入表", || gate.in_flight() == 8).await;
        assert_eq!(
            gate.run(key("overflow"), probe.body("overflow", false))
                .await,
            Err(ReplayGateError::Busy)
        );
        let duplicate = call(&gate, key("a"), probe.body("must-not-run", false));
        until("满载仍可订阅同一路", || {
            gate.waiters(&key("a")) == 2
        })
        .await;
        assert_none_entered(&mut entered, 200).await;
        assert_eq!(probe.in_flight.load(SeqCst), 2);
        let stats = gate.stats();
        assert_eq!((stats.max_concurrent, stats.max_flights), (2, 8));
        assert_eq!((stats.in_flight, stats.waiters, stats.active), (8, 9, 2));
        assert_eq!((stats.peak_in_flight, stats.peak_active), (8, 2));
        assert_eq!((stats.admitted, stats.coalesced, stats.busy), (8, 1, 1));
        assert_eq!((stats.started, stats.finished), (2, 0));
        probe.open();
        for (name, c) in callers {
            let out = c.await.expect("调用方任务").expect("回放结果");
            assert_eq!(*out, format!("out:{name}"));
        }
        assert_eq!(
            *duplicate.await.expect("同键调用方").expect("合并结果"),
            "out:source:a/zh-CN/1"
        );
        assert_eq!(
            probe.calls.load(SeqCst),
            8,
            "每个键各跑一次，拒绝和合并不另开工"
        );
        assert_eq!(probe.max_in_flight.load(SeqCst), 2, "同时在跑至多 2 个");
        assert_eq!(gate.in_flight(), 0);
        let stats = gate.stats();
        assert_eq!((stats.in_flight, stats.waiters, stats.active), (0, 0, 0));
        assert_eq!((stats.started, stats.finished, stats.panicked), (8, 8, 0));
        assert_eq!(stats.peak_active, 2);
        assert_eq!(
            *gate
                .run(key("overflow"), probe.body("overflow", false))
                .await
                .expect("释放后可重试"),
            "out:overflow"
        );
    }

    /// 业务体异常退出：同路的全部等待者都拿到错误，在途表清空，下次同键请求重新开工并成功。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn failed_run_reaches_every_waiter_and_can_be_retried() {
        let gate = Gate::new(2);
        let (probe, mut entered) = Probe::new();
        let callers: Vec<_> = (0..4)
            .map(|_| call(&gate, key("a"), probe.body("a", true)))
            .collect();
        next_entered(&mut entered).await;
        until("4 个调用方都挂在同一路上", || {
            gate.waiters(&key("a")) == 4
        })
        .await;
        probe.open();
        for c in callers {
            assert_eq!(
                c.await.expect("调用方任务"),
                Err(ReplayGateError::Failed),
                "每个等待者都拿到错误"
            );
        }
        assert_eq!(gate.in_flight(), 0, "失败的一路也出表");
        let stats = gate.stats();
        assert_eq!((stats.in_flight, stats.waiters, stats.active), (0, 0, 0));
        assert_eq!((stats.started, stats.finished, stats.panicked), (1, 1, 1));
        assert_eq!(
            (stats.admitted, stats.coalesced, stats.abandoned),
            (1, 3, 0)
        );
        let again = gate
            .run(key("a"), probe.body("a", false))
            .await
            .expect("重试成功");
        assert_eq!(*again, "out:a");
        assert_eq!(probe.calls.load(SeqCst), 2, "重试重新开工");
        assert_eq!(gate.in_flight(), 0);
        let stats = gate.stats();
        assert_eq!((stats.started, stats.finished, stats.panicked), (2, 2, 1));
        assert_eq!((stats.active, stats.peak_active), (0, 1));
    }

    /// 许可随阻塞体持有到业务体结束：开工后丢弃调用方 future 不放许可——此时来的别的键照样排队，
    /// 同时在跑的仍 ≤ 2；被丢弃的两路照样跑完（阻塞体不可中断），结果无人接收。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn dropping_callers_after_start_keeps_the_permit() {
        let gate = Gate::new(2);
        let (probe, mut entered) = Probe::new();
        let a = call(&gate, key("a"), probe.body("a", false));
        let b = call(&gate, key("b"), probe.body("b", false));
        next_entered(&mut entered).await;
        next_entered(&mut entered).await;
        a.abort();
        b.abort();
        until("两路的调用方都已丢弃", || {
            gate.waiters(&key("a")) == 0 && gate.waiters(&key("b")) == 0
        })
        .await;
        assert_eq!(gate.in_flight(), 2, "业务体还在跑，两路仍在表里");
        let c = call(&gate, key("c"), probe.body("c", false));
        until("c 已挂上", || gate.waiters(&key("c")) == 1).await;
        assert_none_entered(&mut entered, 200).await;
        assert_eq!(probe.in_flight.load(SeqCst), 2);
        let stats = gate.stats();
        assert_eq!((stats.in_flight, stats.waiters, stats.active), (3, 1, 2));
        assert_eq!((stats.started, stats.finished), (2, 0));
        probe.open();
        let out = c.await.expect("调用方任务").expect("回放结果");
        assert_eq!(*out, "out:c");
        assert_eq!(probe.calls.load(SeqCst), 3, "被丢弃的两路也跑完了");
        assert_eq!(probe.max_in_flight.load(SeqCst), 2, "并发没有突破上限");
        until("在途表清空", || gate.in_flight() == 0).await;
        let stats = gate.stats();
        assert_eq!((stats.in_flight, stats.waiters, stats.active), (0, 0, 0));
        assert_eq!((stats.started, stats.finished, stats.abandoned), (3, 3, 0));
        assert_eq!(stats.peak_active, 2);
    }

    /// 排队期间调用方全被丢弃：排到许可时不开工、出表；之后同键再来另起一路照常开工。
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn abandoned_flight_does_not_start() {
        let gate = Gate::new(2);
        let (probe, mut entered) = Probe::new();
        let a = call(&gate, key("a"), probe.body("a", false));
        let b = call(&gate, key("b"), probe.body("b", false));
        next_entered(&mut entered).await;
        next_entered(&mut entered).await;
        let c = call(&gate, key("c"), probe.body("c", false));
        until("c 已挂上", || gate.waiters(&key("c")) == 1).await;
        c.abort();
        until("c 的调用方已丢弃", || gate.waiters(&key("c")) == 0).await;
        probe.open();
        assert_eq!(*a.await.expect("调用方任务").expect("结果"), "out:a");
        assert_eq!(*b.await.expect("调用方任务").expect("结果"), "out:b");
        until("在途表清空", || gate.in_flight() == 0).await;
        assert_eq!(probe.calls.load(SeqCst), 2, "无人等待的一路没开工");
        let stats = gate.stats();
        assert_eq!((stats.in_flight, stats.waiters, stats.active), (0, 0, 0));
        assert_eq!((stats.started, stats.finished, stats.abandoned), (2, 2, 1));
        assert_none_entered(&mut entered, 50).await;
        let again = gate
            .run(key("c"), probe.body("c", false))
            .await
            .expect("同键再来照常开工");
        assert_eq!(*again, "out:c");
        assert_eq!(probe.calls.load(SeqCst), 3);
        let stats = gate.stats();
        assert_eq!((stats.started, stats.finished, stats.abandoned), (3, 3, 1));
    }
}
