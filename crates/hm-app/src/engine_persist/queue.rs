//! FIFO 入队额度：只在专用生产线程等待，消费者执行回调时不持本锁。
//! 额度在消费开始时归还；消息数包含已获额度、尚未发进 channel 的消息，不含正在执行的一件。
//! 超出字节预算的单条消息只排一个交接标记；生产者保留载荷，等消费者按 FIFO 到达标记后
//! 经零容量通道交接。生产 actor 因此不能继续制造后续产出，载荷不被丢弃或复制。

use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::{DrainMsg, FlushError, FlushReport, PersistJob};
use crate::engine::EngineDrain;

// 两个 64 件消费批次的突发余量；再多的产出由专用生产线程等待，不转移到第二条积压队列。
pub(super) const CAPACITY: usize = 128;
pub(super) const BYTE_CAPACITY: usize = 32 * 1024 * 1024;

/// 持久化队列的进程内指标。字节数是载荷估算，不能当作 RSS 或内存硬上限。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistQueueStats {
    pub capacity_messages: usize,
    pub capacity_estimated_bytes: usize,
    pub queued_messages: usize,
    pub queued_estimated_bytes: usize,
    pub message_high_water: usize,
    pub estimated_byte_high_water: usize,
    pub backpressure_count: u64,
    pub waiting_producers: usize,
    /// 尚未完成 send 的生产者持有量，另列以免超大交接在诊断中被隐藏；入队交接瞬间可与排队值重叠。
    pub producer_held_messages: usize,
    pub producer_held_estimated_bytes: usize,
    pub producer_held_byte_high_water: usize,
    pub oversized_waiting: usize,
    pub oversized_handoffs: u64,
    pub payload_estimate_failures: u64,
    pub max_payload_estimated_bytes: usize,
    pub max_handoff_wait_ms: u64,
    /// 一个尚未开始消费的空 drain 足以触发 after；也包含仍在等入队额度的空项。
    pub empty_drain_pending: bool,
    pub coalesced_empty_drains: u64,
    /// 已开始消费消息的最长排队时间；尚未消费的消息未结算到此值。
    pub max_queue_wait_ms: u64,
    /// 已结束入队等待（成功、超时或断开）的最长等待时间。
    pub max_admission_wait_ms: u64,
    pub closed: bool,
}

#[derive(Debug)]
struct Shared {
    stats: Mutex<PersistQueueStats>,
    available: Condvar,
}

#[derive(Debug, Clone)]
pub(super) struct Sender {
    tx: mpsc::Sender<Queued>,
    shared: Arc<Shared>,
}

pub(super) struct Receiver {
    rx: mpsc::Receiver<Queued>,
    shared: Arc<Shared>,
}

struct Queued {
    payload: Payload,
    permit: Permit,
    empty: Option<EmptyDrain>,
}

struct EmptyDrain(Arc<Shared>);

enum Payload {
    Inline(DrainMsg),
    Handoff(mpsc::Receiver<DrainMsg>),
}

struct ProducerHeld {
    shared: Arc<Shared>,
    bytes: usize,
    oversized: bool,
}

struct Permit {
    shared: Arc<Shared>,
    bytes: usize,
    admitted: Instant,
}

pub(super) fn channel(capacity: usize) -> (Sender, Receiver) {
    channel_with_limits(capacity, BYTE_CAPACITY)
}

pub(super) fn channel_with_limits(capacity: usize, byte_capacity: usize) -> (Sender, Receiver) {
    assert!(capacity > 0, "持久化队列至少一格");
    assert!(
        byte_capacity >= std::mem::size_of::<Payload>(),
        "至少容纳交接标记或 Flush"
    );
    let (tx, rx) = mpsc::channel();
    let shared = Arc::new(Shared {
        stats: Mutex::new(PersistQueueStats {
            capacity_messages: capacity,
            capacity_estimated_bytes: byte_capacity,
            ..Default::default()
        }),
        available: Condvar::new(),
    });
    (
        Sender {
            tx,
            shared: Arc::clone(&shared),
        },
        Receiver { rx, shared },
    )
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

impl Sender {
    pub(super) fn stats(&self) -> PersistQueueStats {
        self.shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    fn reserve(&self, bytes: usize, timeout: Option<Duration>) -> Option<Permit> {
        let start = Instant::now();
        let mut stats = self
            .shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let fits = |s: &PersistQueueStats| {
            s.queued_messages < s.capacity_messages
                && bytes
                    <= s.capacity_estimated_bytes
                        .saturating_sub(s.queued_estimated_bytes)
        };
        let blocked = !stats.closed && !fits(&stats);
        if blocked {
            stats.backpressure_count = stats.backpressure_count.saturating_add(1);
            stats.waiting_producers += 1;
        }
        while !stats.closed && !fits(&stats) {
            if let Some(timeout) = timeout {
                let remaining = timeout.saturating_sub(start.elapsed());
                if remaining.is_zero() {
                    break;
                }
                (stats, _) = self
                    .shared
                    .available
                    .wait_timeout(stats, remaining)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            } else {
                stats = self
                    .shared
                    .available
                    .wait(stats)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
        }
        if blocked {
            stats.waiting_producers -= 1;
            stats.max_admission_wait_ms = stats.max_admission_wait_ms.max(millis(start.elapsed()));
        }
        if stats.closed || !fits(&stats) {
            return None;
        }
        stats.queued_messages += 1;
        stats.queued_estimated_bytes = stats.queued_estimated_bytes.saturating_add(bytes);
        stats.message_high_water = stats.message_high_water.max(stats.queued_messages);
        stats.estimated_byte_high_water = stats
            .estimated_byte_high_water
            .max(stats.queued_estimated_bytes);
        Some(Permit {
            shared: Arc::clone(&self.shared),
            bytes,
            admitted: Instant::now(),
        })
    }

    /// 入队一份投递；消费线程已退出时把这份原样退回。
    pub(super) fn send_drain(&self, drain: Box<EngineDrain>) -> Result<(), Box<EngineDrain>> {
        self.send(DrainMsg::Deliver(drain)).map_err(|e| match e.0 {
            DrainMsg::Deliver(drain) => drain,
            DrainMsg::Flush(_) | DrainMsg::Job(_) => unreachable!("退回的就是送进去的那份投递"),
        })
    }

    /// 入队一件杂务；消费线程已退出时把这件原样退回。
    pub(super) fn send_job(&self, job: PersistJob) -> Result<(), PersistJob> {
        self.send(DrainMsg::Job(job)).map_err(|e| match e.0 {
            DrainMsg::Job(job) => job,
            DrainMsg::Deliver(_) | DrainMsg::Flush(_) => unreachable!("退回的就是送进去的那件杂务"),
        })
    }

    pub(super) fn send(&self, msg: DrainMsg) -> Result<(), mpsc::SendError<DrainMsg>> {
        let empty = if msg.is_empty_drain() {
            let mut stats = self
                .shared
                .stats
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if stats.closed {
                return Err(mpsc::SendError(msg));
            }
            if stats.empty_drain_pending {
                stats.coalesced_empty_drains = stats.coalesced_empty_drains.saturating_add(1);
                return Ok(());
            }
            stats.empty_drain_pending = true;
            Some(EmptyDrain(Arc::clone(&self.shared)))
        } else {
            None
        };
        let estimate = msg.estimated_bytes();
        let held = ProducerHeld::new(Arc::clone(&self.shared), estimate);
        if held.oversized {
            return self.handoff(msg, empty);
        }
        self.enqueue(msg, held.bytes, None, empty)
    }

    /// 只有 Flush 使用定时入队，它的固定载荷一定能放进预算，不走零容量交接。
    pub(super) fn send_flush(
        &self,
        ack: mpsc::Sender<FlushReport>,
        timeout: Duration,
    ) -> Result<(), FlushError> {
        let msg = DrainMsg::Flush(ack);
        self.enqueue(msg, std::mem::size_of::<DrainMsg>(), Some(timeout), None)
            .map_err(|_| {
                if self.stats().closed {
                    FlushError::Disconnected
                } else {
                    FlushError::AdmissionTimedOut
                }
            })
    }

    fn enqueue(
        &self,
        msg: DrainMsg,
        bytes: usize,
        timeout: Option<Duration>,
        empty: Option<EmptyDrain>,
    ) -> Result<(), mpsc::SendError<DrainMsg>> {
        let Some(permit) = self.reserve(bytes, timeout) else {
            return Err(mpsc::SendError(msg));
        };
        self.tx
            .send(Queued {
                payload: Payload::Inline(msg),
                permit,
                empty,
            })
            .map_err(|error| match error.0.payload {
                Payload::Inline(msg) => mpsc::SendError(msg),
                Payload::Handoff(_) => unreachable!("enqueue 只发送 Inline"),
            })
    }

    fn handoff(
        &self,
        msg: DrainMsg,
        empty: Option<EmptyDrain>,
    ) -> Result<(), mpsc::SendError<DrainMsg>> {
        let started = Instant::now();
        let Some(permit) = self.reserve(std::mem::size_of::<Payload>(), None) else {
            return Err(mpsc::SendError(msg));
        };
        let (deliver, receive) = mpsc::sync_channel(0);
        if self
            .tx
            .send(Queued {
                payload: Payload::Handoff(receive),
                permit,
                empty,
            })
            .is_err()
        {
            return Err(mpsc::SendError(msg));
        }
        // 消费者取到 FIFO 中的标记后才 recv；失败原样退回，调用方走原有同步退路。
        let result = deliver.send(msg);
        let mut stats = self
            .shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stats.max_handoff_wait_ms = stats.max_handoff_wait_ms.max(millis(started.elapsed()));
        if result.is_ok() {
            stats.oversized_handoffs = stats.oversized_handoffs.saturating_add(1);
        }
        result
    }
}

impl Queued {
    fn receive(self) -> Result<DrainMsg, mpsc::RecvError> {
        {
            let mut stats = self
                .permit
                .shared
                .stats
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            stats.max_queue_wait_ms = stats
                .max_queue_wait_ms
                .max(millis(self.permit.admitted.elapsed()));
        }
        // 在等交接之前归还标记额度，不持计数锁等生产者。
        drop(self.permit);
        // 消费开始后到达的空项必须另排一次，不能借已经执行中的 after 漏掉新变化。
        drop(self.empty);
        match self.payload {
            Payload::Inline(msg) => Ok(msg),
            Payload::Handoff(receive) => receive.recv(),
        }
    }
}

impl ProducerHeld {
    fn new(shared: Arc<Shared>, estimate: Option<usize>) -> Self {
        let mut stats = shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let bytes = estimate.unwrap_or(0);
        let oversized = estimate.is_none() || bytes > stats.capacity_estimated_bytes;
        stats.producer_held_messages += 1;
        stats.producer_held_estimated_bytes =
            stats.producer_held_estimated_bytes.saturating_add(bytes);
        stats.producer_held_byte_high_water = stats
            .producer_held_byte_high_water
            .max(stats.producer_held_estimated_bytes);
        stats.max_payload_estimated_bytes = stats.max_payload_estimated_bytes.max(bytes);
        stats.oversized_waiting += usize::from(oversized);
        stats.payload_estimate_failures = stats
            .payload_estimate_failures
            .saturating_add(u64::from(estimate.is_none()));
        drop(stats);
        Self {
            shared,
            bytes,
            oversized,
        }
    }
}

impl Drop for ProducerHeld {
    fn drop(&mut self) {
        let mut stats = self
            .shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stats.producer_held_messages -= 1;
        stats.producer_held_estimated_bytes = stats
            .producer_held_estimated_bytes
            .saturating_sub(self.bytes);
        stats.oversized_waiting -= usize::from(self.oversized);
    }
}

impl Drop for EmptyDrain {
    fn drop(&mut self) {
        self.0
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .empty_drain_pending = false;
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut stats = self
            .shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        stats.queued_messages -= 1;
        stats.queued_estimated_bytes = stats.queued_estimated_bytes.saturating_sub(self.bytes);
        self.shared.available.notify_all();
    }
}

impl Receiver {
    pub(super) fn recv(&self) -> Result<DrainMsg, mpsc::RecvError> {
        loop {
            if let Ok(msg) = self.rx.recv()?.receive() {
                return Ok(msg);
            }
            // 交接前生产者异常退出只撤掉这一个标记，后续 FIFO 仍须继续。
        }
    }

    pub(super) fn try_recv(&self) -> Result<DrainMsg, mpsc::TryRecvError> {
        loop {
            if let Ok(msg) = self.rx.try_recv()?.receive() {
                return Ok(msg);
            }
        }
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.shared
            .stats
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .closed = true;
        self.shared.available.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(n: i64) -> DrainMsg {
        DrainMsg::Deliver(Box::new(crate::engine::EngineDrain {
            matches: vec![(
                hm_contract::types::MatchRecord {
                    ts: n,
                    ..Default::default()
                },
                false,
            )],
            ..Default::default()
        }))
    }

    fn number(msg: DrainMsg) -> i64 {
        let DrainMsg::Deliver(drain) = msg else {
            panic!("应为战绩")
        };
        drain.matches[0].0.ts
    }

    // 等待可观测的实际阻塞状态；不假设生产线程在通知后就已经进了 wait。
    fn wait_for_producer(tx: &Sender) {
        wait_until(|| tx.stats().waiting_producers > 0);
    }

    fn wait_until(ready: impl Fn() -> bool) {
        let start = Instant::now();
        while !ready() {
            assert!(start.elapsed() < Duration::from_secs(5), "未到达待测状态");
            std::thread::yield_now();
        }
    }

    #[test]
    fn empty_storm_keeps_one_slot_and_preserves_following_record_and_flush() {
        let (tx, rx) = channel(3);
        for _ in 0..512 {
            tx.send(DrainMsg::Deliver(Box::default())).unwrap();
        }
        tx.send(drain(7)).unwrap();
        let (ack, barrier) = mpsc::channel();
        tx.send_flush(ack, Duration::ZERO).unwrap();
        let pending = tx.stats();
        assert_eq!(pending.queued_messages, 3);
        assert_eq!(pending.coalesced_empty_drains, 511);
        assert!(pending.empty_drain_pending);
        assert!(rx.recv().unwrap().is_empty_drain());
        assert!(!tx.stats().empty_drain_pending);
        assert_eq!(number(rx.recv().unwrap()), 7);
        let DrainMsg::Flush(ack) = rx.recv().unwrap() else {
            panic!("业务记录之后仍是屏障")
        };
        ack.send(super::FlushReport::default()).unwrap();
        barrier.recv().unwrap();
        assert_eq!(tx.stats().queued_estimated_bytes, 0);
    }

    #[test]
    fn repeated_memory_frames_are_not_coalesced_with_empty_maintenance() {
        let (tx, rx) = channel(3);
        tx.send(DrainMsg::Deliver(Box::default())).unwrap();
        for _ in 0..2 {
            tx.send(DrainMsg::Deliver(Box::new(crate::engine::EngineDrain {
                mem: Some(hm_contract::types::MemReaderVM {
                    bg_rating: Some(7_000),
                    ..Default::default()
                }),
                ..Default::default()
            })))
            .unwrap();
        }
        assert!(rx.recv().unwrap().is_empty_drain());
        for _ in 0..2 {
            let DrainMsg::Deliver(data) = rx.recv().unwrap() else {
                panic!("重复内存帧仍然用于补录重试")
            };
            assert_eq!(data.mem.unwrap().bg_rating, Some(7_000));
        }
        assert_eq!(tx.stats().coalesced_empty_drains, 0);
    }

    #[test]
    fn receiver_exit_releases_empty_marker_and_rejects_later_empty_send() {
        let (tx, rx) = channel(1);
        tx.send(DrainMsg::Deliver(Box::default())).unwrap();
        drop(rx);
        assert!(!tx.stats().empty_drain_pending);
        let error = tx.send(DrainMsg::Deliver(Box::default())).unwrap_err();
        assert!(error.0.is_empty_drain(), "断开必须退回，不能误报合并成功");
    }

    #[test]
    fn byte_budget_blocks_before_message_count_is_full() {
        let bytes = drain(1).estimated_bytes().unwrap();
        let (tx, rx) = channel_with_limits(3, bytes * 2 - 1);
        tx.send(drain(1)).unwrap();
        let second = tx.clone();
        let worker = std::thread::spawn(move || second.send(drain(2)));
        wait_for_producer(&tx);
        let pressure = tx.stats();
        assert_eq!(pressure.queued_messages, 1);
        assert_eq!(pressure.queued_estimated_bytes, bytes);
        assert_eq!(pressure.producer_held_messages, 1);
        assert_eq!(pressure.producer_held_estimated_bytes, bytes);
        assert_eq!(number(rx.recv().unwrap()), 1);
        worker.join().unwrap().unwrap();
        assert_eq!(number(rx.recv().unwrap()), 2);
        let empty = tx.stats();
        assert_eq!(empty.queued_estimated_bytes, 0);
        assert_eq!(empty.producer_held_estimated_bytes, 0);
        assert!(empty.estimated_byte_high_water <= empty.capacity_estimated_bytes);
    }

    #[test]
    fn exact_byte_budget_fits_and_flush_waits_for_byte_credit() {
        let bytes = drain(1).estimated_bytes().unwrap();
        let (tx, rx) = channel_with_limits(3, bytes * 2);
        tx.send(drain(1)).unwrap();
        tx.send(drain(2)).unwrap();
        assert_eq!(tx.stats().queued_estimated_bytes, bytes * 2);
        let persister = super::super::DrainPersister { tx };
        assert_eq!(
            persister.flush_report(Duration::from_millis(20)),
            Err(super::FlushError::AdmissionTimedOut)
        );
        assert_eq!(number(rx.recv().unwrap()), 1);
        assert_eq!(number(rx.recv().unwrap()), 2);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert_eq!(persister.stats().estimated_byte_high_water, bytes * 2);
    }

    fn large_drain() -> DrainMsg {
        let mut msg = drain(2);
        let DrainMsg::Deliver(data) = &mut msg else {
            panic!("战绩")
        };
        data.matches[0].0.note = Some("测".repeat(1024));
        msg
    }

    #[test]
    fn oversized_payload_hands_off_in_fifo_without_entering_the_buffer() {
        let small = drain(1).estimated_bytes().unwrap();
        let (tx, rx) = channel_with_limits(4, small + 2 * std::mem::size_of::<Payload>());
        tx.send(drain(1)).unwrap();
        let large = large_drain();
        let estimate = large.estimated_bytes().unwrap();
        let sender = tx.clone();
        let worker = std::thread::spawn(move || sender.send(large));
        // queued_messages 包含已领额度、尚未发进 channel 的消息，不能把计数当作
        // 入队完成信号。先取得原始两件（暂不消费/归还额度），确认交接标记实际已入队，
        // 才从另一生产者排后序 Flush；否则测试本身可能让 Flush 抢先发送。
        let first = rx.rx.recv().unwrap();
        let handoff = rx.rx.recv().unwrap();
        let pressure = tx.stats();
        assert_eq!(pressure.oversized_waiting, 1);
        assert_eq!(pressure.producer_held_estimated_bytes, estimate);
        assert_eq!(
            pressure.queued_estimated_bytes,
            small + std::mem::size_of::<Payload>()
        );
        assert_eq!(pressure.oversized_handoffs, 0);
        let (ack, barrier) = mpsc::channel();
        tx.send(DrainMsg::Flush(ack)).unwrap();
        assert_eq!(number(first.receive().unwrap()), 1);
        assert_eq!(
            tx.stats().oversized_handoffs,
            0,
            "前序消费不能提前取走大载荷"
        );
        assert_eq!(number(handoff.receive().unwrap()), 2);
        worker.join().unwrap().unwrap();
        assert!(matches!(barrier.try_recv(), Err(mpsc::TryRecvError::Empty)));
        let DrainMsg::Flush(ack) = rx.recv().unwrap() else {
            panic!("屏障在大载荷后")
        };
        ack.send(super::FlushReport::default()).unwrap();
        barrier.recv().unwrap();
        let done = tx.stats();
        assert_eq!(done.oversized_handoffs, 1);
        assert_eq!(done.oversized_waiting, 0);
        assert_eq!(done.producer_held_messages, 0);
        assert_eq!(done.queued_estimated_bytes, 0);
        assert!(done.estimated_byte_high_water <= done.capacity_estimated_bytes);
    }

    #[test]
    fn oversized_waiter_gets_original_payload_back_when_receiver_exits() {
        let (tx, rx) = channel_with_limits(2, drain(1).estimated_bytes().unwrap());
        let sender = tx.clone();
        let worker = std::thread::spawn(move || sender.send(large_drain()));
        wait_until(|| tx.stats().queued_messages == 1);
        drop(rx);
        let msg = worker.join().unwrap().unwrap_err().0;
        let DrainMsg::Deliver(data) = msg else {
            panic!("原始战绩")
        };
        assert_eq!(data.matches[0].0.ts, 2);
        assert_eq!(
            data.matches[0].0.note.as_deref(),
            Some("测".repeat(1024).as_str())
        );
        let ended = tx.stats();
        assert!(ended.closed);
        assert_eq!(ended.oversized_handoffs, 0);
        assert_eq!(ended.oversized_waiting, 0);
        assert_eq!(ended.queued_estimated_bytes, 0);
        assert_eq!(ended.producer_held_estimated_bytes, 0);
    }

    #[test]
    fn cancelled_handoff_marker_does_not_disconnect_the_fifo() {
        let (tx, rx) = channel(3);
        let (producer, receive) = mpsc::sync_channel(0);
        let permit = tx.reserve(std::mem::size_of::<Payload>(), None).unwrap();
        assert!(tx
            .tx
            .send(Queued {
                payload: Payload::Handoff(receive),
                permit,
                empty: None,
            })
            .is_ok());
        drop(producer);
        tx.send(drain(3)).unwrap();
        assert_eq!(number(rx.recv().unwrap()), 3);
        assert_eq!(tx.stats().queued_messages, 0);
        assert_eq!(tx.stats().queued_estimated_bytes, 0);
        assert!(!tx.stats().closed);
    }

    #[test]
    fn capacity_blocks_producer_and_returns_slots_without_losing_fifo() {
        let (tx, rx) = channel(2);
        tx.send(drain(1)).unwrap();
        tx.send(drain(2)).unwrap();
        let bytes = tx.stats().queued_estimated_bytes;
        let third = tx.clone();
        let worker = std::thread::spawn(move || third.send(drain(3)));
        wait_for_producer(&tx);
        let full = tx.stats();
        assert_eq!(full.queued_messages, 2);
        assert_eq!(full.message_high_water, 2);
        assert_eq!(full.backpressure_count, 1);
        assert_eq!(number(rx.recv().unwrap()), 1);
        worker.join().unwrap().unwrap();
        assert_eq!(number(rx.recv().unwrap()), 2);
        assert_eq!(number(rx.recv().unwrap()), 3);
        let empty = tx.stats();
        assert_eq!(empty.queued_messages, 0);
        assert_eq!(empty.queued_estimated_bytes, 0);
        assert_eq!(empty.waiting_producers, 0);
        assert_eq!(empty.message_high_water, 2);
        assert!(empty.estimated_byte_high_water >= bytes);
    }

    #[test]
    fn receiver_exit_wakes_waiters_and_returns_the_original_message() {
        let (tx, rx) = channel(1);
        tx.send(drain(1)).unwrap();
        let blocked = tx.clone();
        let worker = std::thread::spawn(move || blocked.send(drain(2)));
        wait_for_producer(&tx);
        drop(rx);
        let failed = worker.join().unwrap().unwrap_err();
        assert_eq!(number(failed.0), 2);
        let stopped = tx.stats();
        assert!(stopped.closed);
        assert_eq!(stopped.queued_messages, 0);
        assert_eq!(stopped.queued_estimated_bytes, 0);
        assert_eq!(stopped.waiting_producers, 0);
        assert_eq!(number(tx.send(drain(3)).unwrap_err().0), 3);
    }

    #[test]
    fn full_queue_flush_times_out_without_enqueuing_a_late_barrier() {
        let (tx, rx) = channel(1);
        tx.send(drain(1)).unwrap();
        let persister = super::super::DrainPersister { tx };
        let start = Instant::now();
        assert_eq!(
            persister.flush_report(Duration::from_millis(20)),
            Err(super::FlushError::AdmissionTimedOut)
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        let stats = persister.stats();
        assert_eq!(stats.queued_messages, 1);
        assert_eq!(stats.waiting_producers, 0);
        assert_eq!(stats.backpressure_count, 1);
        assert!(stats.max_admission_wait_ms >= 20);
        assert_eq!(number(rx.recv().unwrap()), 1);
        assert!(matches!(rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        assert!(persister.stats().max_queue_wait_ms >= 20);
    }

    #[test]
    fn admitted_flush_timeout_keeps_the_barrier_and_allows_the_next_wait() {
        let (tx, rx) = channel(1);
        let persister = super::super::DrainPersister { tx };
        assert_eq!(
            persister.flush_report(Duration::ZERO),
            Err(super::FlushError::CompletionTimedOut)
        );
        assert_eq!(persister.stats().queued_messages, 1);
        let DrainMsg::Flush(ack) = rx.recv().unwrap() else {
            panic!("已入队屏障仍在原 FIFO");
        };
        assert!(ack.send(super::FlushReport::default()).is_err());
        let waiting = persister.clone();
        let worker = std::thread::spawn(move || waiting.flush_report(Duration::from_secs(5)));
        let DrainMsg::Flush(ack) = rx.recv().unwrap() else {
            panic!("新屏障");
        };
        ack.send(super::FlushReport::default()).unwrap();
        assert_eq!(worker.join().unwrap(), Ok(super::FlushReport::default()));
    }

    #[test]
    fn flush_reports_disconnection_before_admission_or_during_completion() {
        let (tx, rx) = channel(1);
        let persister = super::super::DrainPersister { tx };
        drop(rx);
        assert_eq!(
            persister.flush_report(Duration::from_secs(5)),
            Err(super::FlushError::Disconnected)
        );
        let (tx, rx) = channel(1);
        let persister = super::super::DrainPersister { tx };
        let worker = std::thread::spawn(move || persister.flush_report(Duration::from_secs(5)));
        let DrainMsg::Flush(ack) = rx.recv().unwrap() else {
            panic!("已接受屏障");
        };
        drop(ack);
        assert_eq!(worker.join().unwrap(), Err(super::FlushError::Disconnected));
    }

    #[test]
    fn payload_estimate_counts_nested_data_and_snippet_buffer_capacity() {
        let small = drain(1);
        let mut large = drain(1);
        let DrainMsg::Deliver(data) = &mut large else {
            panic!("战绩")
        };
        data.matches[0].0.note = Some("测".repeat(1024));
        data.mem = Some(hm_contract::types::MemReaderVM {
            arena_choices: Some(vec!["CARD".repeat(1024)]),
            ..Default::default()
        });
        assert!(large.estimated_bytes().unwrap() > small.estimated_bytes().unwrap() + 7_000);
        let before_snippet = large.estimated_bytes().unwrap();
        let DrainMsg::Deliver(data) = &mut large else {
            panic!("战绩")
        };
        data.snippets
            .push(hm_data::matches::snippet::CapturedSnippet {
                source_key: "match-1".into(),
                gz: Vec::with_capacity(65_536),
                meta: hm_data::matches::snippet::SnippetMeta {
                    v: 1,
                    source_key: "match-1".into(),
                    game_type: None,
                    lines: 1,
                    raw_bytes: 1,
                    truncated: false,
                },
            });
        let snippet_delta = large.estimated_bytes().unwrap() - before_snippet;
        assert!(
            (65_536..65_792).contains(&snippet_delta),
            "gzip 的已分配余量也占预算，不能只算 len"
        );
        let (tx, rx) = channel(1);
        let estimate = large.estimated_bytes().unwrap();
        tx.send(large).unwrap();
        assert_eq!(tx.stats().queued_estimated_bytes, estimate);
        drop(rx.recv().unwrap());
        assert_eq!(tx.stats().queued_estimated_bytes, 0);
    }
}
