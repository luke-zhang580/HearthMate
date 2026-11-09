//! 常驻循环的 panic 隔离与退避重启。
//!
//! 日志轮询 / 穿透 60 fps / 内存读取线程 / 引擎定时器 / 跟窗采样 / 进程探测这几条常驻循环，
//! 此前任何一拍 panic 都会让整条循环永久停摆且没有任何提示——穿透循环恰好死在「不穿透」态时，
//! 悬浮层整屏吃鼠标，游戏点不动。存储 flush 循环同样按拍隔离；落库链的持久化线程
//! 按消息隔离：一份投递 panic 只丢那一份、不退避，同样计进这里（[`Supervisor::note_skipped`](crate::supervise::Supervisor::note_skipped)）。
//!
//! 口径：
//!
//! - **每拍**外包 `catch_unwind(AssertUnwindSafe(..))`（异步拍用 [`CatchUnwind`](crate::supervise::CatchUnwind)）；
//! - panic 时记一条 error 日志、重启计数 +1、按连续失败次数指数退避（250 ms 起、封顶 30 s），
//!   **退避后重建该循环的私有状态**再继续（旧状态可能停在半途，不能接着用）；
//! - 成功一拍刷新 `lastTickAt`、清零连续失败；
//! - 计数与时间戳经 `hs.loopHealth` 进状态页（「追踪线程已重启 N 次」）。
//!
//! `AssertUnwindSafe` 的依据：panic 之后本拍的私有状态整体丢弃重建；跨拍共享的只有
//! `AppContext`（`Ctx` 锁毒化时 [`crate::context::AppContext::with`] 已按「继续使用既有状态」处理）、
//! 存储层（各自的锁同样按毒化恢复）与引擎宿主（不在 `Ctx` 里；FrameHub 发布槽的读写锁毒化后
//! 继续使用既有快照）——引擎内部的解析器锁不随循环重建，
//! 中毒时先重置解析器、清中毒标记再继续（`engine::lock_or_recover`）。
//! `AppContext::runtime()` 下的安装目录缓存 / 显示器基线与滚动日志的锁同样按毒化恢复
//! （[`lock_recover`](crate::supervise::lock_recover)；此前三处 `lock()` 失败即放弃，一次 panic 之后整会话失效）。
//!
//! # 主线程回调
//!
//! 上面的续命只覆盖命令线程与这几条循环。事件循环主线程上的回调（托盘菜单、全局热键、窗口事件、
//! `RunEvent` 各分支）panic 时，tao 先暂存 payload、事件循环退出时再 `resume_unwind`，整个进程
//! 以 101 退出。这些入口一律经 [`guard_main`](crate::supervise::guard_main) 就地接住。

use std::future::Future;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::pin::Pin;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::task::{Context, Poll};

/// 事件循环主线程上的回调入口：托盘菜单、全局热键、窗口事件、`RunEvent` 分支。
///
/// tao 0.35 在回调 panic 时把 payload 暂存，事件循环退出时 `panic::resume_unwind`
/// （`event_loop/runner.rs` → `event_loop.rs`）：主线程上任何一处 panic 都让整个应用消失，
/// 而不是只废掉这一个动作。这里就地接住，记一条 error（带入口名），返回 `None`，事件循环照常转。
///
/// `AssertUnwindSafe` 的依据同模块头：跨回调共享的只有 `AppContext` 与存储层，二者的锁都按
/// 毒化恢复；回调自己的局部状态随 panic 一起丢弃。
pub fn guard_main<R>(what: &str, f: impl FnOnce() -> R) -> Option<R> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => Some(r),
        Err(p) => {
            tracing::error!(
                "[supervise] 主线程回调「{what}」panic：{}；已接住，事件循环继续",
                crate::logging::panic_payload_text(p.as_ref()),
            );
            None
        }
    }
}

/// 在阻塞池跑 `f` 并等它返回。闭包 panic 时在调用方续抛（`resume_unwind` 不再走 panic hook，hook
/// 已在阻塞线程上落过盘），由外层的 [`Supervisor::tick_async`] 记重启、退避；任务被取消（运行时关停）时记 warn、
/// 返回 `None`。`what` 是日志里的任务名（带模块前缀）。
///
/// 只给常驻循环的拍体用。外层没有隔离层的地方续抛只会让 tokio 静默收掉整个任务，用 [`blocking_logged`]。
pub async fn blocking<R: Send + 'static>(
    what: &str,
    f: impl FnOnce() -> R + Send + 'static,
) -> Option<R> {
    join_blocking(what, f)
        .await
        .unwrap_or_else(|payload| std::panic::resume_unwind(payload))
}

/// 同 [`blocking`]，但闭包 panic 时记一条 error、返回 `None`：给一次性任务与不受监督的循环用
/// （续抛会让 tokio 收掉整个任务，复位标记、广播这些收尾都不再跑，后续轮次也没了）。
pub async fn blocking_logged<R: Send + 'static>(
    what: &str,
    f: impl FnOnce() -> R + Send + 'static,
) -> Option<R> {
    join_blocking(what, f).await.unwrap_or_else(|payload| {
        tracing::error!(
            "{what}：阻塞任务 panic：{}",
            crate::logging::panic_payload_text(payload.as_ref()),
        );
        None
    })
}

/// [`blocking`] / [`blocking_logged`] 的共同部分：`Err` 是闭包 panic 的载荷。
async fn join_blocking<R: Send + 'static>(
    what: &str,
    f: impl FnOnce() -> R + Send + 'static,
) -> std::thread::Result<Option<R>> {
    match tauri::async_runtime::spawn_blocking(f).await {
        Ok(r) => Ok(Some(r)),
        Err(tauri::Error::JoinError(e)) if e.is_panic() => Err(e.into_panic()),
        Err(e) => {
            tracing::warn!("{what}：阻塞任务未完成：{e}");
            Ok(None)
        }
    }
}

/// 取一把跨拍共享的 `std::sync::Mutex`，毒化时恢复：取回内部数据并**清掉毒化标记**，
/// 第二个返回值表示这一次是不是从毒化里恢复的（调用方据此重置可能停在半途的状态）。
///
/// 只清标记不清数据：数据是否可信由调用方判断（安装目录缓存整份重置，显示器基线照用）。
/// 本函数不打日志——滚动日志自己的锁也经它取，在这里写日志会递归进同一把锁。
pub fn lock_recover<T>(m: &Mutex<T>) -> (MutexGuard<'_, T>, bool) {
    match m.lock() {
        Ok(guard) => (guard, false),
        Err(poisoned) => {
            let guard = poisoned.into_inner();
            m.clear_poison();
            (guard, true)
        }
    }
}

/// 常驻循环编号。顺序即状态页 / `hs.loopHealth.loops` 的顺序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoopId {
    LogWatcher,
    ClickThrough,
    MemoryReader,
    EngineTimers,
    WindowTracker,
    ProcessCheck,
    /// 落库链的单一持久化线程（[`crate::drain::DrainPersister`]）：一份投递 panic
    /// 只丢那一份、线程继续，不退避（[`Supervisor::note_skipped`]）
    DrainPersister,
    /// 存储 flush 循环（写盘防抖 / 竞技场静默窗 / 重试队列，[`crate::store_tasks::spawn_flush_loop`]）
    StoreFlush,
}

impl LoopId {
    pub const ALL: [LoopId; 8] = [
        LoopId::LogWatcher,
        LoopId::ClickThrough,
        LoopId::MemoryReader,
        LoopId::EngineTimers,
        LoopId::WindowTracker,
        LoopId::ProcessCheck,
        LoopId::DrainPersister,
        LoopId::StoreFlush,
    ];

    /// 稳定名（进状态与日志，契约见 `hm_contract::types::LoopHealthVM`）。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            LoopId::LogWatcher => "logWatcher",
            LoopId::ClickThrough => "clickThrough",
            LoopId::MemoryReader => "memoryReader",
            LoopId::EngineTimers => "engineTimers",
            LoopId::WindowTracker => "windowTracker",
            LoopId::ProcessCheck => "processCheck",
            LoopId::DrainPersister => "drainPersister",
            LoopId::StoreFlush => "storeFlush",
        }
    }

    fn index(self) -> usize {
        self as usize
    }
}

/// 退避起点。
pub const RESTART_BACKOFF_BASE_MS: u64 = 250;
/// 退避上限。
pub const RESTART_BACKOFF_MAX_MS: u64 = 30_000;
/// `lastTickAt` 进状态时的取整粒度。
///
/// 穿透循环每 16 ms 一拍：原样下发的话热帧指纹每拍都变，广播去重整个失效。
/// 按 5 s 取整后「循环是否还活着」仍然看得出来，而指纹最多每 5 s 变一次。
pub const LAST_TICK_BUCKET_MS: i64 = 5_000;

/// 第 `consecutive` 次连续 panic 之后的退避时长（[`RESTART_BACKOFF_BASE_MS`] 起翻倍，封顶
/// [`RESTART_BACKOFF_MAX_MS`]）。
#[must_use]
pub fn restart_backoff_ms(consecutive: u32) -> u64 {
    hm_data::backoff::doubling_ms(RESTART_BACKOFF_BASE_MS, consecutive, RESTART_BACKOFF_MAX_MS)
}

#[derive(Debug, Default)]
struct LoopHealth {
    last_tick_at: AtomicI64,
    restarts: AtomicU32,
    consecutive: AtomicU32,
}

/// 一拍的结果。
#[derive(Debug, PartialEq, Eq)]
pub enum Tick<R> {
    Ok(R),
    /// 本拍 panic 了：调用方先等 `backoff_ms` 再重建私有状态
    Panicked {
        backoff_ms: u64,
    },
}

/// 各循环的健康记账（挂在 [`crate::context::AppContext`] 上，锁外、全原子）。
#[derive(Debug, Default)]
pub struct Supervisor {
    loops: [LoopHealth; LoopId::ALL.len()],
}

impl Supervisor {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 跑一拍同步代码。
    pub fn tick<R>(&self, id: LoopId, now_ms: i64, f: impl FnOnce() -> R) -> Tick<R> {
        match catch_unwind(AssertUnwindSafe(f)) {
            Ok(r) => {
                self.note_ok(id, now_ms);
                Tick::Ok(r)
            }
            Err(p) => Tick::Panicked {
                backoff_ms: self.note_panic(id, p.as_ref()),
            },
        }
    }

    /// 跑一拍异步代码（`fut` 在 poll 期间 panic 同样被接住）。
    pub async fn tick_async<'a, R>(
        &self,
        id: LoopId,
        now_ms: impl FnOnce() -> i64,
        fut: impl Future<Output = R> + Send + 'a,
    ) -> Tick<R> {
        match CatchUnwind::new(fut).await {
            Ok(r) => {
                self.note_ok(id, now_ms());
                Tick::Ok(r)
            }
            Err(p) => Tick::Panicked {
                backoff_ms: self.note_panic(id, p.as_ref()),
            },
        }
    }

    /// 成功一拍。
    pub fn note_ok(&self, id: LoopId, now_ms: i64) {
        let h = &self.loops[id.index()];
        h.last_tick_at.store(now_ms, Ordering::Relaxed);
        h.consecutive.store(0, Ordering::Relaxed);
    }

    /// 记一次 panic，返回该等多久再重启。
    pub fn note_panic(&self, id: LoopId, payload: &(dyn std::any::Any + Send)) -> u64 {
        let h = &self.loops[id.index()];
        let restarts = h.restarts.fetch_add(1, Ordering::Relaxed) + 1;
        let consecutive = h.consecutive.fetch_add(1, Ordering::Relaxed) + 1;
        let backoff = restart_backoff_ms(consecutive);
        tracing::error!(
            "[supervise] {} 循环 panic（累计第 {restarts} 次，连续 {consecutive} 次）：{}；{backoff} ms 后重启",
            id.name(),
            crate::logging::panic_payload_text(payload),
        );
        backoff
    }

    /// 记一次「panic 了、这一份丢弃、原地接着处理下一条」（不退避：一份坏数据不该拖慢后面的）。
    /// 与 [`Supervisor::note_panic`] 共用计数，同样进 `hs.loopHealth`。
    pub fn note_skipped(&self, id: LoopId, what: &str, payload: &(dyn std::any::Any + Send)) {
        let h = &self.loops[id.index()];
        let restarts = h.restarts.fetch_add(1, Ordering::Relaxed) + 1;
        h.consecutive.fetch_add(1, Ordering::Relaxed);
        tracing::error!(
            "[supervise] {} 的{what} panic（累计第 {restarts} 次）：{}；已丢弃这一份，继续处理下一条",
            id.name(),
            crate::logging::panic_payload_text(payload),
        );
    }

    #[must_use]
    pub fn restarts(&self, id: LoopId) -> u32 {
        self.loops[id.index()].restarts.load(Ordering::Relaxed)
    }

    #[must_use]
    pub fn total_restarts(&self) -> u32 {
        LoopId::ALL.iter().map(|id| self.restarts(*id)).sum()
    }

    #[must_use]
    pub fn last_tick_at(&self, id: LoopId) -> i64 {
        self.loops[id.index()].last_tick_at.load(Ordering::Relaxed)
    }

    /// `hs.loopHealth`（`lastTickAt` 按 [`LAST_TICK_BUCKET_MS`] 取整，从未跑过的缺省）。
    #[must_use]
    pub fn vm(&self) -> hm_contract::types::LoopHealthVM {
        hm_contract::types::LoopHealthVM {
            restarts: i64::from(self.total_restarts()),
            loops: LoopId::ALL
                .iter()
                .map(|id| {
                    let at = self.last_tick_at(*id);
                    hm_contract::types::LoopHealthEntryVM {
                        name: id.name().to_string(),
                        last_tick_at: (at > 0).then(|| at - at.rem_euclid(LAST_TICK_BUCKET_MS)),
                        restarts: i64::from(self.restarts(*id)),
                    }
                })
                .collect(),
        }
    }
}

/// 把一个 future 的 poll 包进 `catch_unwind`（`futures::FutureExt::catch_unwind` 的最小对位物，
/// 不为这一处引 futures 依赖）。
///
/// `Pin<Box<..>>` 本身是 `Unpin`，所以投影不需要 `unsafe`。
pub struct CatchUnwind<'a, R> {
    inner: Pin<Box<dyn Future<Output = R> + Send + 'a>>,
}

impl<R> std::fmt::Debug for CatchUnwind<'_, R> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CatchUnwind")
    }
}

impl<'a, R> CatchUnwind<'a, R> {
    pub fn new(fut: impl Future<Output = R> + Send + 'a) -> Self {
        CatchUnwind {
            inner: Box::pin(fut),
        }
    }
}

impl<R> Future for CatchUnwind<'_, R> {
    type Output = std::thread::Result<R>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let inner = &mut self.get_mut().inner;
        match catch_unwind(AssertUnwindSafe(|| inner.as_mut().poll(cx))) {
            Ok(Poll::Ready(v)) => Poll::Ready(Ok(v)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(p) => Poll::Ready(Err(p)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{restart_backoff_ms, LoopId, Supervisor, Tick, RESTART_BACKOFF_MAX_MS};

    /// 主线程入口里的 panic 被就地接住（返回 `None`），之后的调用照常执行。
    #[test]
    fn guard_main_swallows_a_panic_and_keeps_going() {
        let mut ran = Vec::new();
        for i in 0..3 {
            let r = super::guard_main("测试入口", || {
                assert!(i != 1, "注入的 panic");
                i * 10
            });
            ran.push(r);
        }
        assert_eq!(ran, vec![Some(0), None, Some(20)]);
    }

    /// 毒化的锁经 `lock_recover` 取回数据、报告「恢复过」，并清掉标记——之后再取就是
    /// 正常的锁（旧实现 `lock() else return` / `.map(..).unwrap_or(false)`：一次 panic 之后整会话失效）。
    #[test]
    fn lock_recover_clears_the_poison_flag() {
        let m = std::sync::Arc::new(std::sync::Mutex::new(7_u32));
        let m2 = std::sync::Arc::clone(&m);
        let joined = std::thread::spawn(move || {
            let _g = m2.lock().expect("持锁");
            panic!("持锁期间 panic");
        })
        .join();
        assert!(joined.is_err());
        assert!(m.is_poisoned(), "夹具：锁已毒化");
        {
            let (mut g, recovered) = super::lock_recover(&m);
            assert!(recovered);
            assert_eq!(*g, 7, "数据仍可取回");
            *g = 8;
        }
        assert!(!m.is_poisoned(), "毒化标记已清");
        let (g, recovered) = super::lock_recover(&m);
        assert!(!recovered);
        assert_eq!(*g, 8);
    }

    /// 源码锁白名单：K2 crate 级 lint：扫整个 hm-app `src/` 生产代码，锁毒化不许「放弃」。
    ///
    /// 源码守卫：hm-app 生产代码里不再有「锁毒化即放弃」的写法——`lock() else`、
    /// `if let Ok(..) = x.lock()`、`lock().map(..)` / `.ok()` / `.is_ok()`（`smoke.rs` 探针与测试文件除外）。
    #[test]
    fn production_locks_never_give_up_on_poison() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for entry in std::fs::read_dir(dir).expect("读 src").flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if path.extension().is_some_and(|x| x == "rs") {
                    out.push(path);
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        walk(&root, &mut files);
        assert!(
            files.len() > 40,
            "夹具：应扫到 hm-app 全部源文件（实际 {}）",
            files.len()
        );
        let re = regex::Regex::new(
            r"\.lock\(\)\s*else|if let Ok\([^)]*\)\s*=\s*[^;{]*\.lock\(\)|\.lock\(\)\s*\.(map|ok|is_ok)\(",
        )
        .expect("正则");
        let mut hits = Vec::new();
        for path in files {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or_default()
                .to_string();
            if name == "smoke.rs" || name == "test_support.rs" || name.ends_with("_tests.rs") {
                continue;
            }
            let src = std::fs::read_to_string(&path).expect("读源文件");
            let prod = src
                .split("\n#[cfg(test)]\nmod tests")
                .next()
                .unwrap_or(&src);
            // 注释行不算（文档里引用旧写法是允许的）
            let code: String = prod
                .lines()
                .map(|l| {
                    if l.trim_start().starts_with("//") {
                        ""
                    } else {
                        l
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            for m in re.find_iter(&code) {
                let line = code[..m.start()].matches('\n').count() + 1;
                hits.push(format!("{name}:{line}"));
            }
        }
        assert!(hits.is_empty(), "锁毒化后不自愈的写法：{hits:?}");
    }

    #[test]
    fn backoff_doubles_then_caps() {
        assert_eq!(restart_backoff_ms(1), 250);
        assert_eq!(restart_backoff_ms(2), 500);
        assert_eq!(restart_backoff_ms(3), 1_000);
        assert_eq!(restart_backoff_ms(40), RESTART_BACKOFF_MAX_MS);
    }

    /// 注入一次 panic 之后，同一条循环继续工作：后续每拍照常执行、计数与时间戳正确。
    #[test]
    fn loop_keeps_running_after_an_injected_panic() {
        let sup = Supervisor::new();
        let mut state_generation = 0_u32;
        let mut worked = Vec::new();
        let mut slept = Vec::new();
        {
            for i in 0..6_i64 {
                let gen = state_generation;
                match sup.tick(LoopId::ClickThrough, 1_000 + i, || {
                    assert!(i != 2, "注入的 panic");
                    (i, gen)
                }) {
                    Tick::Ok(v) => worked.push(v),
                    Tick::Panicked { backoff_ms } => {
                        slept.push(backoff_ms);
                        // 重启 = 重建私有状态
                        state_generation += 1;
                    }
                }
            }
        }
        assert_eq!(worked, vec![(0, 0), (1, 0), (3, 1), (4, 1), (5, 1)]);
        assert_eq!(slept, vec![250]);
        assert_eq!(sup.restarts(LoopId::ClickThrough), 1);
        assert_eq!(sup.total_restarts(), 1);
        assert_eq!(sup.last_tick_at(LoopId::ClickThrough), 1_005);
        assert_eq!(sup.restarts(LoopId::LogWatcher), 0, "别的循环不受影响");
    }

    #[test]
    fn consecutive_panics_back_off_and_success_resets() {
        let sup = Supervisor::new();
        let backoffs: Vec<u64> = (0..3)
            .filter_map(
                |_| match sup.tick(LoopId::EngineTimers, 1, || panic!("x")) {
                    Tick::Panicked { backoff_ms } => Some(backoff_ms),
                    Tick::Ok(()) => None,
                },
            )
            .collect();
        assert_eq!(backoffs, vec![250, 500, 1_000]);
        assert_eq!(sup.tick(LoopId::EngineTimers, 2, || 7), Tick::Ok(7));
        let again = sup.tick(LoopId::EngineTimers, 3, || panic!("y"));
        assert_eq!(
            again,
            Tick::<()>::Panicked { backoff_ms: 250 },
            "成功一拍后连续计数清零"
        );
        assert_eq!(sup.restarts(LoopId::EngineTimers), 4);
    }

    /// 异步拍：panic 发生在 `.await` 之后（第二次 poll）也能接住，循环照常往下走。
    #[test]
    fn async_tick_catches_a_panic_after_an_await_point() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("runtime");
        let sup = Supervisor::new();
        let mut ok = 0;
        {
            rt.block_on(async {
                for i in 0..4 {
                    let r = sup
                        .tick_async(LoopId::LogWatcher, || 10, async move {
                            tokio::task::yield_now().await;
                            assert!(i != 1, "注入的 panic");
                        })
                        .await;
                    if matches!(r, Tick::Ok(())) {
                        ok += 1;
                    }
                }
            });
        }
        assert_eq!(ok, 3);
        assert_eq!(sup.restarts(LoopId::LogWatcher), 1);
        assert_eq!(sup.last_tick_at(LoopId::LogWatcher), 10);
    }

    /// 拍体里阻塞闭包 panic，这一拍按 panic 记账、退避，`loopHealth.storeFlush` 不记成功。
    /// 旧写法 `let _ = spawn_blocking(..).await` 丢掉 JoinError，外层 future 正常结束，`note_ok` 照记。
    #[test]
    fn a_panicking_blocking_closure_is_not_recorded_as_a_healthy_tick() {
        let sup = Supervisor::new();
        let tick =
            tauri::async_runtime::block_on(sup.tick_async(LoopId::StoreFlush, || 10_000, async {
                super::blocking("[test] 注入", || panic!("注入：阻塞闭包 panic")).await;
            }));
        assert_eq!(tick, Tick::<()>::Panicked { backoff_ms: 250 });
        assert_eq!(sup.restarts(LoopId::StoreFlush), 1);
        let vm = serde_json::to_value(sup.vm()).expect("序列化");
        let row = vm["loops"]
            .as_array()
            .and_then(|l| l.iter().find(|r| r["name"] == "storeFlush"))
            .cloned()
            .expect("flush 循环有自己的一行");
        assert_eq!(row["restarts"], serde_json::json!(1));
        assert!(
            row.get("lastTickAt").is_none(),
            "panic 的那一拍不刷新时间戳"
        );

        let ok = tauri::async_runtime::block_on(sup.tick_async(
            LoopId::StoreFlush,
            || 20_000,
            super::blocking("[test] 正常", || 7),
        ));
        assert_eq!(ok, Tick::Ok(Some(7)));
        assert_eq!(sup.last_tick_at(LoopId::StoreFlush), 20_000);
    }

    /// 一次性任务的变体：闭包 panic 记 error、按「没有结果」交回，外层照常往下走（不续抛）。
    #[test]
    fn blocking_logged_hands_back_none_after_a_panic() {
        let out =
            tauri::async_runtime::block_on(super::blocking_logged("[test] 注入", || -> u8 {
                panic!("注入：阻塞闭包 panic")
            }));
        assert_eq!(out, None);
        let out = tauri::async_runtime::block_on(super::blocking_logged("[test] 正常", || 3_u8));
        assert_eq!(out, Some(3));
    }

    /// 持久化线程「丢一份、接着跑」同样计进重启数（状态页据此露出「追踪线程已重启」），
    /// 且在 `hs.loopHealth.loops` 里有自己的一行。
    #[test]
    fn skipped_panics_count_as_restarts_of_their_loop() {
        let sup = Supervisor::new();
        let payload: Box<dyn std::any::Any + Send> = Box::new("坏数据");
        sup.note_skipped(LoopId::DrainPersister, "投递", payload.as_ref());
        sup.note_ok(LoopId::DrainPersister, 20_000);
        assert_eq!(sup.restarts(LoopId::DrainPersister), 1);
        assert_eq!(sup.total_restarts(), 1);
        let vm = serde_json::to_value(sup.vm()).expect("序列化");
        let row = vm["loops"]
            .as_array()
            .and_then(|l| l.iter().find(|r| r["name"] == "drainPersister"))
            .cloned()
            .expect("持久化线程有自己的一行");
        assert_eq!(row["restarts"], serde_json::json!(1));
        assert_eq!(row["lastTickAt"], serde_json::json!(20_000));
    }

    #[test]
    fn vm_buckets_last_tick_and_sums_restarts() {
        let sup = Supervisor::new();
        sup.note_ok(LoopId::LogWatcher, 12_345);
        let _ = sup.tick(LoopId::MemoryReader, 1, || panic!("z"));
        let vm = serde_json::to_value(sup.vm()).expect("序列化");
        assert_eq!(vm["restarts"], serde_json::json!(1));
        assert_eq!(vm["loops"][0]["name"], serde_json::json!("logWatcher"));
        assert_eq!(vm["loops"][0]["lastTickAt"], serde_json::json!(10_000));
        assert!(
            vm["loops"][1].get("lastTickAt").is_none(),
            "从未跑过的循环不给时间戳"
        );
        assert_eq!(vm["loops"][2]["restarts"], serde_json::json!(1));
    }
}
