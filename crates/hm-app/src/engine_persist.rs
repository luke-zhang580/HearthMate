//! 引擎产出的具体 FIFO 持久化队列。独立 OS 线程执行阻塞落盘，Flush 等待前序产出与 after 完成。
//! 本层不依赖应用上下文；引擎线程可以直接入队，不借用任何宿主锁。

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::engine::EngineDrain;

mod queue;
pub use queue::PersistQueueStats;

// 持续追赶不能让 after/健康心跳一直等队列清空。小消息按数量分批，慢 IO 按广播去抖
// 的 80 ms 时间窗分批；只在单件任务完成后检查，不中断落盘，也不改变 FIFO。
const MAX_BATCH_MESSAGES: usize = 64;
const MAX_BATCH_TIME: Duration = Duration::from_millis(80);

/// 持久化线程报出来的健康事件（生产里接 [`crate::supervise::Supervisor`] → `hs.loopHealth`）。
#[derive(Debug)]
pub enum PersistEvent<'a> {
    /// 一批投完、`after` 也跑完了：线程健在
    BatchDone,
    /// 投递（`"投递"`）或 `after`（`"广播回调"`）panic 了：这一份已丢弃，线程继续
    Panicked {
        what: &'static str,
        payload: &'a (dyn std::any::Any + Send),
        /// 丢掉的那份 drain 里要落库的已完成对局数（C8）；杂务 / 广播回调 panic、或 drain 里没有对局时为 0
        matches: u32,
    },
}

/// 一份 drain 里要落库的已完成对局数（C8）：好友局在「记录好友对战」关着时本来就不落库，不算。
///
/// 投递 panic 时整份丢弃，这些对局就没存上；panic 若发生在战绩落库之后（竞技场那一步），会多数——
/// 投递是一个整体回调，看不到它走到了哪一步，宁可多提示一次也不漏。
#[must_use]
pub fn persistable_matches(drain: &EngineDrain) -> u32 {
    let n = drain
        .matches
        .iter()
        .filter(|(rec, _)| {
            hm_core::tracker::model::should_persist_match(
                rec.game_type.as_deref(),
                !drain.skip_friendly_matches,
            )
        })
        .count();
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// 交给持久化线程的一件杂务（IR2-H-09）：返回是否有数据变化（变了由 `after` 广播）。
pub type PersistJob = Box<dyn FnOnce() -> bool + Send>;

/// 已到达的 FIFO 屏障收据；它不证明存储层的普通 IO 错误已恢复。
/// 计数是本次 worker 启动以来、截至该屏障的累计数，不因重试 Flush 或超时丢失。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlushReport {
    pub deliver_panics: u64,
    pub job_panics: u64,
    pub after_panics: u64,
    /// 最后一次 after 未成功，下一批仍须重试派生状态发布。
    pub after_pending: bool,
}

/// 屏障未取得收据的原因；与收据里的投递 / 后处理失败分别报告。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlushError {
    AdmissionTimedOut,
    CompletionTimedOut,
    Disconnected,
}

enum DrainMsg {
    Deliver(Box<EngineDrain>),
    Flush(mpsc::Sender<FlushReport>),
    /// 与投递同一条 FIFO 的杂务（启动时的待写队列重投等），panic 同样只丢这一件
    Job(PersistJob),
}

/// 单一持久化线程的句柄（`app.manage` 一份）。
#[derive(Debug, Clone)]
pub struct DrainPersister {
    tx: queue::Sender,
}

impl DrainMsg {
    // 完全空的 drain 只用来触发 after。带内存快照的帧即使与上帧相同，也可能用于
    // 侧车补录重试、过期清理或礼包学习，不参与合并。
    fn is_empty_drain(&self) -> bool {
        let Self::Deliver(drain) = self else {
            return false;
        };
        let EngineDrain {
            matches,
            arena_events,
            deck_blocks,
            memory_deck,
            skip_friendly_matches: _,
            mem,
            snippets,
        } = drain.as_ref();
        matches.is_empty()
            && arena_events.is_empty()
            && deck_blocks.is_empty()
            && memory_deck.is_none()
            && mem.is_none()
            && snippets.is_empty()
    }

    // 结构体本体 + JSON 载荷字节 + gzip 缓冲容量。仅遍历，不创建第二份 JSON 树或字符串。
    // 其余分配器余量、Job 捕获的堆对象不可内省：这是载荷预算，不是进程 RSS 硬闸。
    fn estimated_bytes(&self) -> Option<usize> {
        let mut size = PayloadSize(std::mem::size_of::<Self>(), false);
        match self {
            Self::Deliver(drain) => {
                // 不用 ..，新增产出字段时必须同时确定估算口径。
                let EngineDrain {
                    matches,
                    arena_events,
                    deck_blocks,
                    memory_deck,
                    skip_friendly_matches,
                    mem,
                    snippets,
                } = drain.as_ref();
                size.0 += std::mem::size_of::<EngineDrain>();
                size.add_json(&(
                    matches,
                    arena_events,
                    deck_blocks,
                    memory_deck,
                    skip_friendly_matches,
                    mem,
                ));
                for snippet in snippets {
                    size.0 = size.0.saturating_add(snippet.gz.capacity());
                    size.add_json(&(&snippet.source_key, &snippet.meta));
                }
            }
            Self::Job(job) => size.0 += std::mem::size_of_val(job.as_ref()),
            Self::Flush(_) => {}
        }
        (!size.1).then_some(size.0)
    }
}

struct PayloadSize(usize, bool);

impl PayloadSize {
    fn add_json(&mut self, value: &impl serde::Serialize) {
        if let Err(error) = serde_json::to_writer(&mut *self, value) {
            self.1 = true;
            tracing::warn!("[drain] 载荷字节估算未完成：{error}");
        }
    }
}

impl std::io::Write for PayloadSize {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 = self.0.saturating_add(bytes.len());
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl std::fmt::Debug for DrainMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DrainMsg::Deliver(_) => f.write_str("Deliver"),
            DrainMsg::Flush(_) => f.write_str("Flush"),
            DrainMsg::Job(_) => f.write_str("Job"),
        }
    }
}

impl DrainPersister {
    /// 起持久化线程。
    ///
    /// - `deliver`：投一份，返回是否有数据变化（生产里是 `drain::deliver_drain`）；
    /// - `after`：一批消息投完（队列暂时空了、遇到 Flush，或达到 64 件 / 80 ms）调一次，
    ///   参数是这批里有没有变化；单件慢任务仍须等它完成；
    /// - `health`：每批的健康事件（见 [`PersistEvent`]）。
    ///
    /// `deliver` / `after` 的 panic 被接住。线程起不来时返回 `None`，
    /// 调用方退回同步投递。
    pub fn spawn(
        deliver: impl FnMut(&EngineDrain) -> bool + Send + 'static,
        after: impl FnMut(bool) + Send + 'static,
        health: impl FnMut(PersistEvent<'_>) + Send + 'static,
    ) -> Option<Self> {
        Self::spawn_with_clock(deliver, after, health, Instant::now)
    }

    // 注入单调时钟，让批次耗时边界可在实际 worker 上验证，不依赖机器速度或 sleep。
    fn spawn_with_clock(
        deliver: impl FnMut(&EngineDrain) -> bool + Send + 'static,
        after: impl FnMut(bool) + Send + 'static,
        health: impl FnMut(PersistEvent<'_>) + Send + 'static,
        now: impl Fn() -> Instant + Send + 'static,
    ) -> Option<Self> {
        Self::spawn_on_queue(queue::channel(queue::CAPACITY), deliver, after, health, now)
    }

    #[cfg(test)]
    pub(crate) fn spawn_with_test_budget(
        byte_capacity: usize,
        deliver: impl FnMut(&EngineDrain) -> bool + Send + 'static,
        after: impl FnMut(bool) + Send + 'static,
    ) -> Option<Self> {
        Self::spawn_on_queue(
            queue::channel_with_limits(queue::CAPACITY, byte_capacity),
            deliver,
            after,
            |_| {},
            Instant::now,
        )
    }

    fn spawn_on_queue(
        (tx, rx): (queue::Sender, queue::Receiver),
        mut deliver: impl FnMut(&EngineDrain) -> bool + Send + 'static,
        mut after: impl FnMut(bool) + Send + 'static,
        mut health: impl FnMut(PersistEvent<'_>) + Send + 'static,
        now: impl Fn() -> Instant + Send + 'static,
    ) -> Option<Self> {
        std::thread::Builder::new()
            .name("engine-drain".to_string())
            .spawn(move || {
                let mut changed = false;
                let mut report = FlushReport::default();
                while let Ok(first) = rx.recv() {
                    let started = now();
                    let mut processed = 0;
                    let mut ack = None;
                    let mut next = Some(first);
                    // 不提前取下一件：达到批次边界时，余下消息（含 Flush）仍在原 FIFO。
                    while let Some(msg) = next.take() {
                        match msg {
                            DrainMsg::Deliver(d) => {
                                match catch_unwind(AssertUnwindSafe(|| deliver(&d))) {
                                    Ok(c) => changed |= c,
                                    Err(payload) => {
                                        // 可能已落了一半（战绩落了、竞技场没落）：这批照样广播
                                        changed = true;
                                        report.deliver_panics =
                                            report.deliver_panics.saturating_add(1);
                                        health(PersistEvent::Panicked {
                                            what: "投递",
                                            payload: payload.as_ref(),
                                            matches: persistable_matches(&d),
                                        });
                                    }
                                }
                            }
                            DrainMsg::Flush(sender) => {
                                // 屏障仅覆盖此前工作。先提交这一批的 after 并确认，
                                // 后续消息留在队列里，不能延长本次 Flush 的等待。
                                ack = Some(sender);
                                break;
                            }
                            DrainMsg::Job(job) => match catch_unwind(AssertUnwindSafe(job)) {
                                Ok(c) => changed |= c,
                                Err(payload) => {
                                    changed = true;
                                    report.job_panics = report.job_panics.saturating_add(1);
                                    health(PersistEvent::Panicked {
                                        what: "杂务",
                                        payload: payload.as_ref(),
                                        matches: 0,
                                    });
                                }
                            },
                        }
                        processed += 1;
                        if processed >= MAX_BATCH_MESSAGES
                            || now().duration_since(started) >= MAX_BATCH_TIME
                        {
                            break;
                        }
                        next = rx.try_recv().ok();
                    }
                    let batch_changed = std::mem::take(&mut changed);
                    match catch_unwind(AssertUnwindSafe(|| after(batch_changed))) {
                        Ok(()) => {
                            report.after_pending = false;
                            health(PersistEvent::BatchDone);
                        }
                        Err(payload) => {
                            // 同步会话可能已成功、广播却未执行。下一批即使没有新数据，
                            // 也要重试发布；不重投已经落盘的 drain，不在空队列上自旋。
                            changed = true;
                            report.after_pending = true;
                            report.after_panics = report.after_panics.saturating_add(1);
                            health(PersistEvent::Panicked {
                                what: "广播回调",
                                payload: payload.as_ref(),
                                matches: 0,
                            });
                        }
                    }
                    if let Some(ack) = ack {
                        let _ = ack.send(report);
                    }
                }
            })
            .map_err(|e| tracing::error!("[drain] 起持久化线程失败，退回同步投递：{e}"))
            .ok()?;
        Some(Self { tx })
    }

    /// 入队一份。actor 在取走产出的同一次命令内调用，入队顺序等于取走顺序。
    /// 128 格或 32 MiB 估算载荷预算满时暂停生产线程；单条超预算载荷按 FIFO 直接交接。
    /// 未开始消费的完全空 drain 合并为一份，仍保留 after；内存帧不合并。
    /// 调用方不得持宿主 / 存储锁。
    ///
    /// 线程已退出时把原份退回（`Err`），调用方改为同步投递。
    pub fn send(&self, drain: EngineDrain) -> Result<(), Box<EngineDrain>> {
        self.tx
            .send(DrainMsg::Deliver(Box::new(drain)))
            .map_err(|e| match e.0 {
                DrainMsg::Deliver(d) => d,
                DrainMsg::Flush(_) | DrainMsg::Job(_) => Box::default(),
            })
    }

    /// 把一件杂务排进持久化线程（与投递同一条 FIFO；IR2-H-09：启动时的待写队列重投不在
    /// 事件循环主线程上逐条 fsync）。线程已退出时把原件退回（`Err`），调用方自己找地方跑。
    pub fn run_job(&self, job: PersistJob) -> Result<(), PersistJob> {
        self.tx.send(DrainMsg::Job(job)).map_err(|e| match e.0 {
            DrainMsg::Job(job) => job,
            // 送进去的就是 Job，退回来的也只会是它
            DrainMsg::Deliver(_) | DrainMsg::Flush(_) => Box::new(|| false),
        })
    }

    /// 观测积压与背压；只读计数，不等待落盘或引擎线程。
    #[must_use]
    pub fn stats(&self) -> PersistQueueStats {
        self.tx.stats()
    }

    /// 等此刻之前入队的全部执行完（含 `after` 尝试）；仅表示屏障已到达。
    /// 需要判定投递或后处理是否失败的生产调用方应读取 [`Self::flush_report`]。
    pub fn flush(&self, timeout: Duration) -> bool {
        self.flush_report(timeout).is_ok()
    }

    /// 等屏障到达并取得截至该屏障的失败收据。后序工作不会改变这份收据。
    /// 同一份时间预算覆盖等待队列空位与等待确认，慢盘时退出不会卡在入队阶段。
    pub fn flush_report(&self, timeout: Duration) -> Result<FlushReport, FlushError> {
        let started = Instant::now();
        let (ack_tx, ack_rx) = mpsc::channel();
        self.tx
            .send_flush(ack_tx, timeout.saturating_sub(started.elapsed()))?;
        ack_rx
            .recv_timeout(timeout.saturating_sub(started.elapsed()))
            .map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => FlushError::CompletionTimedOut,
                mpsc::RecvTimeoutError::Disconnected => FlushError::Disconnected,
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{DrainMsg, DrainPersister, FlushReport};
    use std::sync::{mpsc, Arc, Mutex};
    use std::time::{Duration, Instant};

    /// 投递 / 杂务 panic 后仍到达屏障；after 的失败单独报告，未发布变化留到下一批。
    /// 第二次屏障没有新数据，仍须重试发布，已经执行的 drain 和杂务不能重投。
    #[test]
    fn flush_reports_failures_and_retries_publication_without_redelivering() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let (release, gate) = mpsc::channel();
        let deliveries = Arc::new(AtomicUsize::new(0));
        let jobs = Arc::new(AtomicUsize::new(0));
        let afters = Arc::new(Mutex::new(Vec::new()));
        let fixed_now = Instant::now();
        let count = Arc::clone(&deliveries);
        let published = Arc::clone(&afters);
        let persister = DrainPersister::spawn_with_clock(
            move |_| {
                gate.recv_timeout(Duration::from_secs(5)).unwrap();
                count.fetch_add(1, Ordering::SeqCst);
                panic!("注入：投递部分完成后失败");
            },
            move |changed| {
                let first = {
                    let mut calls = published.lock().unwrap();
                    calls.push(changed);
                    calls.len() == 1
                };
                assert!(!first, "注入：会话已同步但广播未完成");
            },
            |_| {},
            move || fixed_now,
        )
        .unwrap();
        persister.send(Default::default()).unwrap();
        let count = Arc::clone(&jobs);
        persister
            .run_job(Box::new(move || {
                count.fetch_add(1, Ordering::SeqCst);
                panic!("注入：杂务失败");
            }))
            .unwrap_or_else(|_| panic!("排入杂务"));
        let (ack, report) = mpsc::channel();
        persister
            .tx
            .send_flush(ack, Duration::from_secs(5))
            .unwrap();
        release.send(()).unwrap();
        let first = report.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(
            first,
            FlushReport {
                deliver_panics: 1,
                job_panics: 1,
                after_panics: 1,
                after_pending: true,
            }
        );
        let retried = persister.flush_report(Duration::from_secs(5)).unwrap();
        assert_eq!(
            retried,
            FlushReport {
                after_pending: false,
                ..first
            }
        );
        assert_eq!(*afters.lock().unwrap(), [true, true]);
        assert_eq!(deliveries.load(Ordering::SeqCst), 1);
        assert_eq!(jobs.load(Ordering::SeqCst), 1);
        let clean = persister.flush_report(Duration::from_secs(5)).unwrap();
        assert_eq!(clean, retried, "后续成功不能抹去本次运行的失败累计");
        assert_eq!(*afters.lock().unwrap(), [true, true, false]);
    }

    /// 空批的 after 也有会话同步职责；失败后不能因为没有业务变化而漏掉重试。
    #[test]
    fn failed_empty_after_is_pending_until_a_later_success() {
        use std::sync::atomic::{AtomicBool, Ordering};
        let fail = Arc::new(AtomicBool::new(true));
        let fault = Arc::clone(&fail);
        let afters = Arc::new(Mutex::new(Vec::new()));
        let published = Arc::clone(&afters);
        let persister = DrainPersister::spawn(
            |_| panic!("没有投递"),
            move |changed| {
                published.lock().unwrap().push(changed);
                assert!(!fault.load(Ordering::SeqCst), "注入：后处理失败");
            },
            |_| {},
        )
        .unwrap();
        let first = persister.flush_report(Duration::from_secs(5)).unwrap();
        let second = persister.flush_report(Duration::from_secs(5)).unwrap();
        assert_eq!(first.after_panics, 1);
        assert!(first.after_pending);
        assert_eq!(second.after_panics, 2);
        assert!(second.after_pending);
        fail.store(false, Ordering::SeqCst);
        let recovered = persister.flush_report(Duration::from_secs(5)).unwrap();
        assert_eq!(
            recovered,
            FlushReport {
                after_pending: false,
                ..second
            }
        );
        assert_eq!(*afters.lock().unwrap(), [false, true, true]);
        assert_eq!(first.after_panics, 1, "已发出的收据不受后序失败影响");
    }

    /// after 也承担会话同步。积压里的空项可以合并，但已开始的回调不能替代下一次同步。
    #[test]
    fn coalesced_empty_drains_keep_initial_and_later_after_callbacks() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let revision = Arc::new(AtomicUsize::new(1));
        let observed_revision = Arc::clone(&revision);
        let delivered = Arc::new(AtomicUsize::new(0));
        let deliveries = Arc::clone(&delivered);
        let (entered, first_entered) = mpsc::channel();
        let (release, first_gate) = mpsc::channel();
        let (observed, observations) = mpsc::channel();
        let (release_after, after_gate) = mpsc::channel();
        let mut first_after = true;
        let start = Instant::now();
        let persister = DrainPersister::spawn_with_clock(
            move |_| {
                deliveries.fetch_add(1, Ordering::SeqCst);
                false
            },
            move |_| {
                let _ = observed.send(observed_revision.load(Ordering::SeqCst));
                if std::mem::take(&mut first_after) {
                    after_gate.recv_timeout(Duration::from_secs(5)).unwrap();
                }
            },
            |_| {},
            move || start,
        )
        .expect("持久化线程");
        persister
            .run_job(Box::new(move || {
                entered.send(()).unwrap();
                first_gate.recv_timeout(Duration::from_secs(5)).unwrap();
                false
            }))
            .unwrap_or_else(|_| panic!("前序阻塞"));
        first_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        for _ in 0..512 {
            persister.send(Default::default()).unwrap();
        }
        let pending = persister.stats();
        release.send(()).unwrap();
        let initial = observations.recv_timeout(Duration::from_secs(5)).unwrap();
        let initial_deliveries = delivered.load(Ordering::SeqCst);
        // after 已经读取旧版本但尚未结束；新版本必须由下一次 after 看到。
        revision.store(2, Ordering::SeqCst);
        for _ in 0..512 {
            persister.send(Default::default()).unwrap();
        }
        let next_pending = persister.stats();
        release_after.send(()).unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        assert_eq!(initial, 1);
        assert_eq!(initial_deliveries, 1);
        assert_eq!(pending.queued_messages, 1);
        assert_eq!(pending.coalesced_empty_drains, 511);
        assert_eq!(next_pending.queued_messages, 1);
        assert_eq!(next_pending.coalesced_empty_drains, 1_022);
        assert_eq!(delivered.load(Ordering::SeqCst), 2);
        assert_eq!(observations.try_iter().next(), Some(2));
        assert!(!persister.stats().empty_drain_pending);
    }

    /// 连续有消息时也要发布已完成的变化；用后续阻塞任务证实 after 已先发生，
    /// 不靠 sleep 或消费者恰好追上生产者。混排 drain/job 同时核对 FIFO 和变化累积。
    #[test]
    fn busy_queue_publishes_completed_changes_before_later_work() {
        let (first_started, first_entered) = mpsc::channel();
        let (release_first, first_release) = mpsc::channel();
        let (later_started, later_entered) = mpsc::channel();
        let (release_later, later_release) = mpsc::channel();
        let (after_done, afters) = mpsc::channel();
        let (healthy, health) = mpsc::channel();
        let order = Arc::new(Mutex::new(Vec::new()));
        let delivered = Arc::clone(&order);
        let published = Arc::clone(&order);
        let start = Instant::now();
        let persister = DrainPersister::spawn_with_clock(
            move |_| {
                first_started.send(()).unwrap();
                first_release.recv_timeout(Duration::from_secs(5)).unwrap();
                delivered.lock().unwrap().push(0);
                false
            },
            move |changed| {
                let _ = after_done.send((published.lock().unwrap().clone(), changed));
            },
            move |event| {
                if matches!(event, super::PersistEvent::BatchDone) {
                    let _ = healthy.send(());
                }
            },
            move || start,
        )
        .expect("持久化线程");
        persister.send(Default::default()).unwrap();
        first_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        for n in 1..64 {
            let order = Arc::clone(&order);
            persister
                .run_job(Box::new(move || {
                    order.lock().unwrap().push(n);
                    n == 63
                }))
                .unwrap_or_else(|_| panic!("排入积压任务"));
        }
        let later_order = Arc::clone(&order);
        persister
            .run_job(Box::new(move || {
                later_started.send(()).unwrap();
                later_release.recv_timeout(Duration::from_secs(5)).unwrap();
                later_order.lock().unwrap().push(64);
                false
            }))
            .unwrap_or_else(|_| panic!("排入后续阻塞任务"));
        release_first.send(()).unwrap();
        later_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let published = afters.try_recv();
        let heartbeat = health.try_recv();
        release_later.send(()).unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        assert_eq!(
            published.ok(),
            Some(((0..64).collect(), true)),
            "后续任务仍阻塞时，前 64 件已完成的变化必须发布"
        );
        assert!(heartbeat.is_ok(), "积压期间仍应报告批次完成");
        assert_eq!(*order.lock().unwrap(), (0..=64).collect::<Vec<_>>());
        assert!(afters.try_iter().all(|(_, changed)| !changed), "变化不串批");
    }

    /// 不足 64 件但 IO 已耗尽时间窗时也必须收尾；第二批从新的起点计时，
    /// 前一批的 changed 不泄漏。时钟由任务推进，精确覆盖 79/80 ms 边界。
    #[test]
    fn slow_queue_publishes_at_time_boundary_and_resets_each_batch() {
        use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

        let ticks = Arc::new(AtomicU64::new(0));
        let delivered = Arc::new(AtomicUsize::new(0));
        let (first_started, first_entered) = mpsc::channel();
        let (release_first, first_release) = mpsc::channel();
        let (later_started, later_entered) = mpsc::channel();
        let (release_later, later_release) = mpsc::channel();
        let (after_done, afters) = mpsc::channel();
        let published = Arc::clone(&delivered);
        let clock = Arc::clone(&ticks);
        let start = Instant::now();
        let persister = DrainPersister::spawn_with_clock(
            |_| false,
            move |changed| {
                let _ = after_done.send((published.load(Ordering::SeqCst), changed));
            },
            |_| {},
            move || start + Duration::from_millis(clock.load(Ordering::SeqCst)),
        )
        .expect("持久化线程");
        persister
            .run_job(Box::new(move || {
                first_started.send(()).unwrap();
                first_release.recv_timeout(Duration::from_secs(5)).unwrap();
                false
            }))
            .unwrap_or_else(|_| panic!("暂停消费以排好任务"));
        first_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        for (n, elapsed) in [79, 80, 159, 160].into_iter().enumerate() {
            let ticks = Arc::clone(&ticks);
            let delivered = Arc::clone(&delivered);
            persister
                .run_job(Box::new(move || {
                    delivered.fetch_add(1, Ordering::SeqCst);
                    ticks.store(elapsed, Ordering::SeqCst);
                    n == 0
                }))
                .unwrap_or_else(|_| panic!("排入慢任务"));
        }
        persister
            .run_job(Box::new(move || {
                later_started.send(()).unwrap();
                later_release.recv_timeout(Duration::from_secs(5)).unwrap();
                false
            }))
            .unwrap_or_else(|_| panic!("排入后续阻塞任务"));
        release_first.send(()).unwrap();
        later_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let published = afters.try_iter().collect::<Vec<_>>();
        release_later.send(()).unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        assert_eq!(published, vec![(2, true), (4, false)]);
    }

    /// Flush 恰好排在满批之后时，前一批 after 未完成也不能先确认；
    /// after 完成后应确认屏障，仍不等待屏障后面的阻塞任务。
    #[test]
    fn flush_at_batch_boundary_waits_for_publication_but_not_later_work() {
        let (first_started, first_entered) = mpsc::channel();
        let (release_first, first_release) = mpsc::channel();
        let (after_started, after_entered) = mpsc::channel();
        let (release_after, after_release) = mpsc::channel();
        let (later_started, later_entered) = mpsc::channel();
        let (release_later, later_release) = mpsc::channel();
        let start = Instant::now();
        let persister = DrainPersister::spawn_with_clock(
            move |_| {
                first_started.send(()).unwrap();
                first_release.recv_timeout(Duration::from_secs(5)).unwrap();
                true
            },
            move |changed| {
                if changed {
                    after_started.send(()).unwrap();
                    after_release.recv_timeout(Duration::from_secs(5)).unwrap();
                }
            },
            |_| {},
            move || start,
        )
        .expect("持久化线程");
        persister.send(Default::default()).unwrap();
        first_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        for _ in 1..64 {
            persister
                .run_job(Box::new(|| false))
                .unwrap_or_else(|_| panic!("排满一批"));
        }
        let (ack, barrier) = mpsc::channel();
        persister.tx.send(DrainMsg::Flush(ack)).unwrap();
        persister
            .run_job(Box::new(move || {
                later_started.send(()).unwrap();
                later_release.recv_timeout(Duration::from_secs(5)).unwrap();
                false
            }))
            .unwrap_or_else(|_| panic!("排入后序任务"));
        release_first.send(()).unwrap();
        after_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let premature = barrier.try_recv();
        release_after.send(()).unwrap();
        later_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let flushed = barrier.try_recv();
        release_later.send(()).unwrap();
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(matches!(premature, Err(mpsc::TryRecvError::Empty)));
        assert!(flushed.is_ok(), "满批后的屏障不应等待后序任务");
    }

    /// 前序任务、屏障、后序阻塞任务都已入队时，屏障应在后序任务释放前确认，
    /// 并且前序变化已经经过 after。通道确定顺序，不依赖线程调度或 sleep。
    #[test]
    fn flush_finishes_its_after_before_later_blocked_work() {
        let (first_started, first_entered) = mpsc::channel();
        let (release_first, first_release) = mpsc::channel();
        let (later_started, later_entered) = mpsc::channel();
        let (release_later, later_release) = mpsc::channel();
        let (after_done, afters) = mpsc::channel();
        let persister = DrainPersister::spawn(
            |_| false,
            move |changed| {
                let _ = after_done.send(changed);
            },
            |_| {},
        )
        .expect("持久化线程");
        persister
            .run_job(Box::new(move || {
                first_started.send(()).unwrap();
                first_release.recv_timeout(Duration::from_secs(5)).unwrap();
                true
            }))
            .unwrap_or_else(|_| panic!("排入前序任务"));
        first_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        let (ack, barrier) = mpsc::channel();
        persister.tx.send(DrainMsg::Flush(ack)).unwrap();
        persister
            .run_job(Box::new(move || {
                later_started.send(()).unwrap();
                later_release.recv_timeout(Duration::from_secs(5)).unwrap();
                panic!("注入：屏障之后的杂务失败");
            }))
            .unwrap_or_else(|_| panic!("排入后序任务"));
        release_first.send(()).unwrap();
        later_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        // 先保存断言结果并释放后序任务，失败时也不遗留阻塞线程。
        let flushed = barrier.try_recv();
        let changed = afters.try_recv();
        release_later.send(()).unwrap();
        assert_eq!(
            flushed.ok(),
            Some(FlushReport::default()),
            "屏障不等待后序任务，也不把后序失败算进此前收据"
        );
        assert_eq!(changed.ok(), Some(true), "确认前必须完成前序 after");
        assert_eq!(
            persister
                .flush_report(Duration::from_secs(5))
                .unwrap()
                .job_panics,
            1
        );
    }
}
