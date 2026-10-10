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
//! - 调用方在引擎锁内「取走 + 入队」**一气呵成**（S5 起是引擎锁，此前是 `Ctx` 锁；入队是无界
//!   mpsc 的 `send`，纯内存，不违反「锁内不做 IO」）：入队顺序 == 取走顺序；
//! - 本模块起**一条**线程按 FIFO 投递（`deliver`），一批消息投完再调一次 `after(changed)`
//!   （今日战绩切片回喂 + 广播）；
//! - [`DrainPersister::flush`] 等队列排空（`--replay` 要在 dump 之前落库、退出前要落完）。
//!
//! 用专用 OS 线程而不是 tokio 任务：投递全是阻塞磁盘 IO，且 `--replay` 在事件循环起来之前就要用。
//!
//! # panic 隔离（A2-05）
//!
//! 每条消息的投递、每批之后的 `after` 各包一层 `catch_unwind`：一份 drain 在 hm-data 里 panic
//! 只丢这一份（记 error、经 [`PersistEvent::Panicked`] 进 `hs.loopHealth`），线程接着处理队列里
//! 的下一条。旧实现线程直接退出、`rx` 随之析构——已入队的 drain（追赶期常有成批的竞技场分块
//! 与战绩）既不落库也不退回调用方，`flush` 立刻返回 `false`，之后的 `send` 才开始退回同步投递。
//! 不重投 panic 的那一份：确定性的 panic 重投只会无限循环。
//!
//! C8：丢掉的那一份里带已完成对局（要落库的战绩）时，[`PersistEvent::Panicked`] 带上局数，生产里记进
//! `hs.lostMatches`，主窗据此提示「刚才那局战绩没能保存」；只带竞技场分块 / 卡组块之类的不算。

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
#[derive(Debug)]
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
    /// - `deliver`：投一份，返回是否有数据变化（生产里是 [`crate::app::deliver_drain`]）；
    /// - `after`：一批消息投完（队列暂时空了）调一次，参数是这批里有没有变化；
    /// - `health`：每批的健康事件（见 [`PersistEvent`]）。
    ///
    /// `deliver` / `after` 的 panic 被接住（见模块头「panic 隔离」）。线程起不来时返回 `None`，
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
                let mut acks: Vec<mpsc::Sender<()>> = Vec::new();
                while let Ok(first) = rx.recv() {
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
                            DrainMsg::Flush(ack) => acks.push(ack),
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
    use super::{DrainPersister, PersistEvent};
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

    /// IR2-H-09：杂务与投递同一条 FIFO（先入队先执行），返回的「有变化」汇进这一批的 `after`；
    /// 杂务 panic 只丢这一件、计一次健康事件，线程接着处理后面的消息。
    #[test]
    fn jobs_share_the_fifo_with_drains_and_feed_after() {
        let order: Arc<Mutex<Vec<String>>> = Arc::default();
        let afters: Arc<Mutex<Vec<bool>>> = Arc::default();
        let panics: Arc<Mutex<Vec<&'static str>>> = Arc::default();
        let (gate_tx, gate_rx) = std::sync::mpsc::channel::<()>();
        let gate_rx = Mutex::new(gate_rx);
        let persister = {
            let (order, afters, panics) =
                (Arc::clone(&order), Arc::clone(&afters), Arc::clone(&panics));
            DrainPersister::spawn(
                move |d| {
                    let ts = d.matches[0].0.ts;
                    if ts == 1 {
                        // 第一批投递时等用例把后面的消息都排好，保证它们落在同一批里
                        let _ = gate_rx
                            .lock()
                            .expect("锁")
                            .recv_timeout(Duration::from_secs(5));
                    }
                    order.lock().expect("锁").push(format!("drain{ts}"));
                    false
                },
                move |changed| afters.lock().expect("锁").push(changed),
                move |event| {
                    if let PersistEvent::Panicked { what, .. } = event {
                        panics.lock().expect("锁").push(what);
                    }
                },
            )
            .expect("起线程")
        };
        persister.send(batch(1)).expect("入队");
        let job_order = Arc::clone(&order);
        persister
            .run_job(Box::new(move || {
                job_order.lock().expect("锁").push("job".to_string());
                true
            }))
            .map_err(|_| "线程已退出")
            .expect("排杂务");
        persister
            .run_job(Box::new(|| -> bool { panic!("坏杂务") }))
            .map_err(|_| "线程已退出")
            .expect("排杂务");
        persister.send(batch(2)).expect("入队");
        let _ = gate_tx.send(());
        assert!(persister.flush(Duration::from_secs(5)), "排空");
        assert_eq!(
            *order.lock().expect("锁"),
            vec!["drain1", "job", "drain2"],
            "杂务按入队顺序夹在两份投递之间"
        );
        assert_eq!(*panics.lock().expect("锁"), vec!["杂务"]);
        assert!(
            afters.lock().expect("锁").iter().any(|c| *c),
            "杂务报了变化：这一批的 after 要广播"
        );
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

    /// A2-05：某一份投递 panic（hm-data 竞技场 / 战绩逻辑的下标越界之类）只丢那一份，
    /// 已入队的后续 drain 照常落库，`flush` 照常等到排空；旧实现线程直接退出、rx 随之析构，
    /// 已入队的 2、3 既不落库也不退回，`flush` 立刻返回 false。
    #[test]
    fn a_panicking_drain_is_skipped_and_the_queue_keeps_flowing() {
        let delivered: Arc<Mutex<Vec<i64>>> = Arc::default();
        let events: Arc<Mutex<Vec<String>>> = Arc::default();
        let gate = Arc::new(std::sync::Barrier::new(2));
        let persister = {
            let (delivered, gate) = (Arc::clone(&delivered), Arc::clone(&gate));
            let events = Arc::clone(&events);
            DrainPersister::spawn(
                move |d| {
                    let ts = d.matches[0].0.ts;
                    if ts == 0 {
                        gate.wait(); // 等测试把 1 / 2 / 3 都塞进队列
                    }
                    assert!(ts != 1, "注入：投递 ts=1 时 panic");
                    delivered.lock().expect("锁").push(ts);
                    true
                },
                |_| {},
                move |e| events.lock().expect("锁").push(event_text(&e)),
            )
            .expect("起线程")
        };
        for n in 0..4 {
            assert!(persister.send(batch(n)).is_ok(), "入队：{n}");
        }
        gate.wait();
        assert!(
            persister.flush(Duration::from_secs(5)),
            "线程还活着：flush 等到排空"
        );
        assert_eq!(
            *delivered.lock().expect("锁"),
            vec![0, 2, 3],
            "只丢 panic 的那一份"
        );
        assert!(
            persister.send(batch(9)).is_ok(),
            "之后照常入队，不退回同步投递"
        );
        assert!(persister.flush(Duration::from_secs(5)));
        assert_eq!(delivered.lock().expect("锁").last(), Some(&9));
        let events = events.lock().expect("锁").clone();
        assert_eq!(
            events.iter().filter(|e| e.starts_with("panicked")).count(),
            1,
            "panic 报一次（进 hs.loopHealth）：{events:?}"
        );
        assert!(
            events[0].contains("投递") && events[0].contains("ts=1"),
            "{events:?}"
        );
        assert!(events.iter().any(|e| e == "batch"), "之后的批次照常报健在");
    }

    /// C8：投递 panic 时上报这份 drain 里要落库的对局数——带一局战绩报 1；不带对局（只有竞技场分块之类）报 0；
    /// 「记录好友对战」关着时的好友局本来就不落库，也报 0。杂务 panic 不带对局，报 0。
    #[test]
    fn a_panicking_drain_reports_the_matches_it_dropped() {
        let reported: Arc<Mutex<Vec<(&'static str, u32)>>> = Arc::default();
        let persister = {
            let reported = Arc::clone(&reported);
            DrainPersister::spawn(
                |_| -> bool { panic!("注入：每份投递都 panic") },
                |_| {},
                move |e| {
                    if let PersistEvent::Panicked { what, matches, .. } = e {
                        reported.lock().expect("锁").push((what, matches));
                    }
                },
            )
            .expect("起线程")
        };
        persister.send(batch(1)).expect("入队");
        persister.send(EngineDrain::default()).expect("入队");
        let friendly = EngineDrain {
            matches: vec![(
                MatchRecord {
                    ts: 2,
                    game_type: Some("GT_VS_FRIEND".to_string()),
                    ..MatchRecord::default()
                },
                false,
            )],
            skip_friendly_matches: true,
            ..EngineDrain::default()
        };
        persister.send(friendly).expect("入队");
        persister
            .run_job(Box::new(|| -> bool { panic!("坏杂务") }))
            .map_err(|_| "线程已退出")
            .expect("排杂务");
        assert!(persister.flush(Duration::from_secs(5)), "排空");
        assert_eq!(
            *reported.lock().expect("锁"),
            vec![("投递", 1), ("投递", 0), ("投递", 0), ("杂务", 0)]
        );
    }

    /// 同一份里两局战绩、一局是不记的好友局：只数要落库的那一局；好友局开着记录时两局都算。
    #[test]
    fn persistable_matches_skips_unrecorded_friendly_games() {
        let mut drain = batch(1);
        drain.matches.push((
            MatchRecord {
                ts: 2,
                game_type: Some("GT_VS_FRIEND".to_string()),
                ..MatchRecord::default()
            },
            false,
        ));
        drain.skip_friendly_matches = true;
        assert_eq!(super::persistable_matches(&drain), 1);
        drain.skip_friendly_matches = false;
        assert_eq!(super::persistable_matches(&drain), 2);
        assert_eq!(super::persistable_matches(&EngineDrain::default()), 0);
    }

    fn event_text(e: &PersistEvent<'_>) -> String {
        match e {
            PersistEvent::BatchDone => "batch".to_string(),
            PersistEvent::Panicked {
                what,
                payload,
                matches,
            } => format!(
                "panicked {what} matches={matches}: {}",
                crate::logging::panic_payload_text(*payload)
            ),
        }
    }

    /// 一批之后的 `after`（今日战绩回喂 + 广播）panic 同样隔离：flush 照常返回、下一批照常投。
    #[test]
    fn a_panicking_after_hook_does_not_stop_the_thread() {
        let afters = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let persister = {
            let afters = Arc::clone(&afters);
            DrainPersister::spawn(
                |_| true,
                move |_| {
                    let n = afters.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    assert!(n != 0, "注入：第一批的 after panic");
                },
                |_| {},
            )
            .expect("起线程")
        };
        persister.send(batch(1)).expect("入队");
        assert!(
            persister.flush(Duration::from_secs(5)),
            "after panic 之后线程还在"
        );
        persister.send(batch(2)).expect("入队");
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(afters.load(std::sync::atomic::Ordering::SeqCst) >= 2);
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
                |_| {},
            )
            .expect("起线程")
        };
        persister.send(batch(7)).expect("入队");
        assert!(persister.flush(Duration::from_secs(5)));
        assert!(afters.lock().expect("锁").contains(&true));
    }
}
