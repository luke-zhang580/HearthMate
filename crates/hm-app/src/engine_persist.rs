//! 引擎产出的具体 FIFO 持久化队列。独立 OS 线程执行阻塞落盘，Flush 等待前序产出与 after 完成。
//! 本层不依赖应用上下文；引擎线程可以直接入队，不借用任何宿主锁。

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::mpsc;
use std::time::Duration;

use crate::engine::EngineDrain;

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

enum DrainMsg {
    Deliver(Box<EngineDrain>),
    Flush(mpsc::Sender<()>),
    /// 与投递同一条 FIFO 的杂务（启动时的待写队列重投等），panic 同样只丢这一件
    Job(PersistJob),
}

/// 单一持久化线程的句柄（`app.manage` 一份）。
#[derive(Debug, Clone)]
pub struct DrainPersister {
    tx: mpsc::Sender<DrainMsg>,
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
    /// - `after`：一批消息投完（队列暂时空了，或遇到 Flush 屏障）调一次，参数是这批里有没有变化；
    /// - `health`：每批的健康事件（见 [`PersistEvent`]）。
    ///
    /// `deliver` / `after` 的 panic 被接住。线程起不来时返回 `None`，
    /// 调用方退回同步投递。
    pub fn spawn(
        mut deliver: impl FnMut(&EngineDrain) -> bool + Send + 'static,
        mut after: impl FnMut(bool) + Send + 'static,
        mut health: impl FnMut(PersistEvent<'_>) + Send + 'static,
    ) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<DrainMsg>();
        std::thread::Builder::new()
            .name("engine-drain".to_string())
            .spawn(move || {
                let mut changed = false;
                while let Ok(first) = rx.recv() {
                    let mut ack = None;
                    let mut next = Some(first);
                    // 一次把已到的消息都投完，再做一次 after（广播本身有 80 ms 去抖）
                    while let Some(msg) = next.take() {
                        match msg {
                            DrainMsg::Deliver(d) => {
                                match catch_unwind(AssertUnwindSafe(|| deliver(&d))) {
                                    Ok(c) => changed |= c,
                                    Err(payload) => {
                                        // 可能已落了一半（战绩落了、竞技场没落）：这批照样广播
                                        changed = true;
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
                                    health(PersistEvent::Panicked {
                                        what: "杂务",
                                        payload: payload.as_ref(),
                                        matches: 0,
                                    });
                                }
                            },
                        }
                        next = rx.try_recv().ok();
                    }
                    let batch_changed = std::mem::take(&mut changed);
                    match catch_unwind(AssertUnwindSafe(|| after(batch_changed))) {
                        Ok(()) => health(PersistEvent::BatchDone),
                        Err(payload) => health(PersistEvent::Panicked {
                            what: "广播回调",
                            payload: payload.as_ref(),
                            matches: 0,
                        }),
                    }
                    if let Some(ack) = ack {
                        let _ = ack.send(());
                    }
                }
            })
            .map_err(|e| tracing::error!("[drain] 起持久化线程失败，退回同步投递：{e}"))
            .ok()?;
        Some(Self { tx })
    }

    /// 入队一份。actor 在取走产出的同一次命令内调用，入队顺序等于取走顺序。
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

    /// 等此刻之前入队的全部投完（含 `after`）；超时返回 `false`。
    pub fn flush(&self, timeout: Duration) -> bool {
        let (ack_tx, ack_rx) = mpsc::channel();
        if self.tx.send(DrainMsg::Flush(ack_tx)).is_err() {
            return false;
        }
        ack_rx.recv_timeout(timeout).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{DrainMsg, DrainPersister};
    use std::sync::mpsc;
    use std::time::Duration;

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
                false
            }))
            .unwrap_or_else(|_| panic!("排入后序任务"));
        release_first.send(()).unwrap();
        later_entered.recv_timeout(Duration::from_secs(5)).unwrap();
        // 先保存断言结果并释放后序任务，失败时也不遗留阻塞线程。
        let flushed = barrier.try_recv();
        let changed = afters.try_recv();
        release_later.send(()).unwrap();
        assert!(flushed.is_ok(), "屏障不应等待后序任务");
        assert_eq!(changed.ok(), Some(true), "确认前必须完成前序 after");
        assert!(persister.flush(Duration::from_secs(5)));
    }
}
