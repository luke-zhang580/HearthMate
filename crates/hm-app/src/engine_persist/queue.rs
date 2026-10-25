//! FIFO 入队额度：只在专用生产线程等待，消费者执行回调时不持本锁。
//! 额度在消费开始时归还；消息数包含已获额度、尚未发进 channel 的消息，不含正在执行的一件。

use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use super::DrainMsg;

// 两个 64 件消费批次的突发余量；再多的产出由专用生产线程等待，不转移到第二条积压队列。
pub(super) const CAPACITY: usize = 128;

/// 持久化队列的进程内指标。字节数是载荷估算，不能当作 RSS 或内存硬上限。
#[derive(Debug, Clone, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistQueueStats {
    pub capacity_messages: usize,
    pub queued_messages: usize,
    pub queued_estimated_bytes: usize,
    pub message_high_water: usize,
    pub estimated_byte_high_water: usize,
    pub backpressure_count: u64,
    pub waiting_producers: usize,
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
    msg: DrainMsg,
    permit: Permit,
}

struct Permit {
    shared: Arc<Shared>,
    bytes: usize,
    admitted: Instant,
}

pub(super) fn channel(capacity: usize) -> (Sender, Receiver) {
    assert!(capacity > 0, "持久化队列至少一格");
    let (tx, rx) = mpsc::channel();
    let shared = Arc::new(Shared {
        stats: Mutex::new(PersistQueueStats {
            capacity_messages: capacity,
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
        let blocked = !stats.closed && stats.queued_messages == stats.capacity_messages;
        if blocked {
            stats.backpressure_count = stats.backpressure_count.saturating_add(1);
            stats.waiting_producers += 1;
        }
        while !stats.closed && stats.queued_messages == stats.capacity_messages {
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
        if stats.closed || stats.queued_messages == stats.capacity_messages {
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

    pub(super) fn send(&self, msg: DrainMsg) -> Result<(), mpsc::SendError<DrainMsg>> {
        self.send_with_timeout(msg, None)
    }

    pub(super) fn send_with_timeout(
        &self,
        msg: DrainMsg,
        timeout: Option<Duration>,
    ) -> Result<(), mpsc::SendError<DrainMsg>> {
        let Some(permit) = self.reserve(msg.estimated_bytes(), timeout) else {
            return Err(mpsc::SendError(msg));
        };
        self.tx
            .send(Queued { msg, permit })
            .map_err(|error| mpsc::SendError(error.0.msg))
    }
}

impl Queued {
    fn receive(self) -> DrainMsg {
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
        self.msg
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
        self.rx.recv().map(Queued::receive)
    }

    pub(super) fn try_recv(&self) -> Result<DrainMsg, mpsc::TryRecvError> {
        self.rx.try_recv().map(Queued::receive)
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
                hm_core::types::MatchRecord {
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
        let start = Instant::now();
        while tx.stats().waiting_producers == 0 {
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "生产者未进入背压等待"
            );
            std::thread::yield_now();
        }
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
        assert!(!persister.flush(Duration::from_millis(20)));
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
    fn payload_estimate_counts_large_nested_data_and_raw_snippet_bytes() {
        let small = drain(1);
        let mut large = drain(1);
        let DrainMsg::Deliver(data) = &mut large else {
            panic!("战绩")
        };
        data.matches[0].0.note = Some("测".repeat(1024));
        data.mem = Some(hm_core::types::MemReaderVM {
            arena_choices: Some(vec!["CARD".repeat(1024)]),
            ..Default::default()
        });
        assert!(large.estimated_bytes() > small.estimated_bytes() + 7_000);
        let before_snippet = large.estimated_bytes();
        let DrainMsg::Deliver(data) = &mut large else {
            panic!("战绩")
        };
        data.snippets
            .push(hm_data::matches::snippet::CapturedSnippet {
                source_key: "match-1".into(),
                gz: vec![0; 32_768],
                meta: hm_data::matches::snippet::SnippetMeta {
                    v: 1,
                    source_key: "match-1".into(),
                    game_type: None,
                    lines: 1,
                    raw_bytes: 1,
                    truncated: false,
                },
            });
        let snippet_delta = large.estimated_bytes() - before_snippet;
        assert!(
            (32_768..33_024).contains(&snippet_delta),
            "gzip 只按原始字节计数"
        );
        let (tx, rx) = channel(1);
        let estimate = large.estimated_bytes();
        tx.send(large).unwrap();
        assert_eq!(tx.stats().queued_estimated_bytes, estimate);
        drop(rx.recv().unwrap());
        assert_eq!(tx.stats().queued_estimated_bytes, 0);
    }
}
