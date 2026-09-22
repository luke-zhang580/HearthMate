//! 引擎产出的单一持久化线程（AR-08）。
//!
//! # 为什么
//!
//! [`crate::app::drain_engine`] 由 watcher 的 tail / 冷启动追赶、引擎定时器（250 ms）、`--replay`
//! 三处并发调用。以前每个调用方在 `Ctx` 锁内取走一份 [`EngineDrain`]，**出锁后各自投递**：
//! 线程 A 先取走第 1 批、线程 B 后取走第 2 批，B 却可能先落库——跨批次的落库顺序不保证
//! （竞技场 `ContainsBegin` / `Contains` / `Pick` 的先后、战绩与补录的先后都依赖它）。
//!
//! # 怎么做
//!
//! - 调用方在 `Ctx` 锁内「取走 + 入队」**一气呵成**（入队是无界 mpsc 的 `send`，纯内存，
//!   不违反「锁内不做 IO」）：入队顺序 == 取走顺序；
//! - 本模块起**一条**线程按 FIFO 投递（`deliver`），一批消息投完再调一次 `after(changed)`
//!   （今日战绩切片回喂 + 广播）；
//! - [`DrainPersister::flush`] 等队列排空（`--replay` 要在 dump 之前落库、退出前要落完）。
//!
//! 用专用 OS 线程而不是 tokio 任务：投递全是阻塞磁盘 IO，且 `--replay` 在事件循环起来之前就要用。

use std::sync::mpsc;
use std::time::Duration;

use crate::engine::EngineDrain;

enum DrainMsg {
    Deliver(Box<EngineDrain>),
    Flush(mpsc::Sender<()>),
}

/// 单一持久化线程的句柄（`app.manage` 一份）。
#[derive(Debug)]
pub struct DrainPersister {
    tx: mpsc::Sender<DrainMsg>,
}

impl std::fmt::Debug for DrainMsg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DrainMsg::Deliver(_) => f.write_str("Deliver"),
            DrainMsg::Flush(_) => f.write_str("Flush"),
        }
    }
}

impl DrainPersister {
    /// 起持久化线程。
    ///
    /// - `deliver`：投一份，返回是否有数据变化（生产里是 [`crate::app::deliver_drain`]）；
    /// - `after`：一批消息投完（队列暂时空了）调一次，参数是这批里有没有变化。
    ///
    /// 线程起不来时返回 `None`，调用方退回同步投递。
    pub fn spawn(
        mut deliver: impl FnMut(&EngineDrain) -> bool + Send + 'static,
        mut after: impl FnMut(bool) + Send + 'static,
    ) -> Option<Self> {
        let (tx, rx) = mpsc::channel::<DrainMsg>();
        std::thread::Builder::new()
            .name("engine-drain".to_string())
            .spawn(move || {
                let mut changed = false;
                let mut acks: Vec<mpsc::Sender<()>> = Vec::new();
                while let Ok(first) = rx.recv() {
                    let mut next = Some(first);
                    // 一次把已到的消息都投完，再做一次 after（广播本身有 80 ms 去抖）
                    while let Some(msg) = next.take() {
                        match msg {
                            DrainMsg::Deliver(d) => changed |= deliver(&d),
                            DrainMsg::Flush(ack) => acks.push(ack),
                        }
                        next = rx.try_recv().ok();
                    }
                    after(std::mem::take(&mut changed));
                    for ack in acks.drain(..) {
                        let _ = ack.send(());
                    }
                }
            })
            .map_err(|e| tracing::error!("[drain] 起持久化线程失败，退回同步投递：{e}"))
            .ok()?;
        Some(Self { tx })
    }

    /// 入队一份。**调用方应在取走它的同一次持锁内调用**，入队顺序才等于取走顺序。
    ///
    /// 线程已退出时把原份退回（`Err`），调用方改为同步投递。
    pub fn send(&self, drain: EngineDrain) -> Result<(), EngineDrain> {
        self.tx
            .send(DrainMsg::Deliver(Box::new(drain)))
            .map_err(|e| match e.0 {
                DrainMsg::Deliver(d) => *d,
                DrainMsg::Flush(_) => EngineDrain::default(),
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
    use super::DrainPersister;
    use crate::engine::EngineDrain;
    use hm_core::types::MatchRecord;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn batch(n: i64) -> EngineDrain {
        EngineDrain {
            matches: vec![(
                MatchRecord {
                    ts: n,
                    ..MatchRecord::default()
                },
                false,
            )],
            ..EngineDrain::default()
        }
    }

    /// AR-08：两个调用方并发 drain，落库顺序 == 取走顺序。
    ///
    /// 场景是旧实现下必然乱序的那种：第 1 批的投递要等「第 2 批已投」（最多 500 ms）。
    /// 旧实现（出锁后各自投递）里 B 线程先投第 2 批，顺序成了 [2, 1]；单一持久化线程里
    /// 第 2 批只能排在第 1 批之后，等待超时后顺序是 [1, 2]。
    #[test]
    fn concurrent_drains_are_delivered_in_take_order() {
        let delivered: Arc<Mutex<Vec<i64>>> = Arc::default();
        let second_done = Arc::new((Mutex::new(false), std::sync::Condvar::new()));
        let persister = {
            let delivered = Arc::clone(&delivered);
            let second_done = Arc::clone(&second_done);
            DrainPersister::spawn(
                move |d| {
                    let ts = d.matches[0].0.ts;
                    if ts == 1 {
                        let (lock, cv) = &*second_done;
                        let done = lock.lock().expect("锁");
                        let _ = cv
                            .wait_timeout_while(done, Duration::from_millis(500), |d| !*d)
                            .expect("等");
                    }
                    delivered.lock().expect("锁").push(ts);
                    if ts == 2 {
                        let (lock, cv) = &*second_done;
                        *lock.lock().expect("锁") = true;
                        cv.notify_all();
                    }
                    true
                },
                |_| {},
            )
            .expect("起线程")
        };
        let persister = Arc::new(persister);
        // 充当 `Ctx` 锁 + 引擎里的待取队列
        let engine: Arc<Mutex<Vec<i64>>> = Arc::new(Mutex::new(vec![1, 2]));
        let take_and_enqueue = |engine: &Mutex<Vec<i64>>, persister: &DrainPersister| {
            let mut queue = engine.lock().expect("锁");
            let n = queue.remove(0);
            persister.send(batch(n)).expect("入队");
        };
        let (taken_tx, taken_rx) = std::sync::mpsc::channel();
        let a = {
            let (engine, persister) = (Arc::clone(&engine), Arc::clone(&persister));
            std::thread::spawn(move || {
                take_and_enqueue(&engine, &persister);
                let _ = taken_tx.send(());
            })
        };
        // B 一定在 A 取走第 1 批之后才取
        taken_rx.recv().expect("A 取走");
        let b = {
            let (engine, persister) = (Arc::clone(&engine), Arc::clone(&persister));
            std::thread::spawn(move || take_and_enqueue(&engine, &persister))
        };
        a.join().expect("A");
        b.join().expect("B");
        assert!(persister.flush(Duration::from_secs(5)), "队列没排空");
        assert_eq!(*delivered.lock().expect("锁"), vec![1, 2]);
    }

    /// `after` 在一批投完后调用，flush 等到它跑完才返回。
    #[test]
    fn flush_waits_for_after_hook() {
        let afters: Arc<Mutex<Vec<bool>>> = Arc::default();
        let persister = {
            let afters = Arc::clone(&afters);
            DrainPersister::spawn(
                |d| !d.matches.is_empty(),
                move |c| {
                    afters.lock().expect("锁").push(c);
                },
            )
            .expect("起线程")
        };
        persister.send(batch(7)).expect("入队");
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(afters.lock().expect("锁").contains(&true));
    }
}
