//! 存储层锁序的调试期断言（A2-04 = C1-02）。
//!
//! 存储锁与 AppContext 的设置串行闸、广播锁、发布槽统一登记；竞技场、卡库及云服务的锁在数据层内部闭合。
//! 设置内容与壳层状态是独立叶子，帧装配依次采样。其余小锁（窗口几何缓存、补建闸门、
//! 集成发布状态、渲染层日志闸、设置到达序）只做内存交换，持锁不取其它锁。锁序只靠注释约束时，
//! 历史上的 memo ↔ cloud_state、cards ↔ cloud_state 反序曾造成多线程死锁：
//! std `RwLock` 写优先（有写者排队时挡住新读者），两个读者反序、再各来一个排队写者即成环。
//!
//! 这里给每把锁一个秩（[`LockRank`]，**先取秩小的**），debug 构建里每条线程记下自己
//! 持着哪些秩；取锁**之前**检查新锁的秩严格大于已持有的全部秩，违反即 panic——
//! 在阻塞之前就把反序报出来，而不是等真撞上时整个进程挂死。同秩重入同样算违例：
//! std `RwLock` 的递归读锁在有写者排队时一样会自锁。
//!
//! 守卫是原守卫的包装：先放锁、再注销秩。release 构建里记账整个编译掉。

use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::{Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// 存储与宿主状态锁的秩：**声明顺序即取锁顺序**（先上后下），
/// 跨锁嵌套只许自上而下。
///
/// 主要嵌套边见 `stores.rs` 模块头；实际取锁由包装守卫检查。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LockRank {
    /// 设置类命令的串行闸（`AppContext::settings_serial`，AR-01；IR2-A-08 入秩）：持着它跑设置副作用，
    /// 其中 `StreamerFlush` 同步推帧（→ 广播锁 → 存储 / 引擎 / `Ctx`）
    SettingsSerial,
    /// 设置落盘闸：持它短取设置内容准备作业及记账；文件和凭据 IO 在内容锁外。
    SettingsIo,
    /// 广播水位 + 串行化锁（`AppContext::broadcast`，AR-14；IR2-A-08 入秩）：帧装配持着它采数据面
    /// （全部存储锁）、引擎、`Ctx`、FrameHub；**持着任何存储锁 / 引擎 / `Ctx` 都不得取它**
    Broadcaster,
    /// 引擎夹具交换闸（测试借出引擎时串行化）。生产引擎为专用线程单写者，没有这把锁。
    #[cfg(test)]
    Engine,
    DeckLib,
    /// 品质档案的落盘串行闸（C1-06）：持着它短持 `quality` 取作业、锁外写盘、再短持 `quality` 记账
    QualityIo,
    Quality,
    Archetypes,
    Art,
    Official,
    /// 取数客户端槽位（只在换 `Arc` 时短持）
    Http,
    /// 存档问题快照（B4-02）：**叶子**，只存 / 取
    IssueBoard,
    /// 分片记忆化：**叶子**，持着它不得再取任何锁（构建一律在锁外）
    Memo,
    /// 状态流的每窗 Channel 订阅表（`AppContext::frame_channels`，w0-channel）：投递时持着广播锁取它
    /// （正序），订阅 / 摘除时不持任何锁；**持着它只做 Channel 投递 / 换表项，不取任何带秩锁**。
    /// 排在 `Ctx` 之前：`Ctx` 锁内碰订阅表在 debug 构建当场报反序
    FrameChannels,
    /// 设置内容叶子：锁内仅准备作业、读取快照与记账，不做 IO。
    Settings,
    /// 窗口与进程壳层叶子；保留原 ctx 秩名称，锁内不做 IO 或借出引擎。
    Ctx,
    /// FrameHub 的发布槽（[`crate::engine_host::FrameHub`]；IR2-A-08 入秩）：**叶子**，只换 / 克隆 `Arc`。
    /// 引擎锁内发布事实、`Ctx` 锁内读事实都是正序
    FrameHub,
}

impl LockRank {
    /// 全部秩，按取锁顺序（自检用例据此核对声明顺序与字段名唯一）。
    #[cfg(test)]
    pub const ALL: [LockRank; 17] = [
        LockRank::SettingsSerial,
        LockRank::SettingsIo,
        LockRank::Broadcaster,
        LockRank::Engine,
        LockRank::DeckLib,
        LockRank::QualityIo,
        LockRank::Quality,
        LockRank::Archetypes,
        LockRank::Art,
        LockRank::Official,
        LockRank::Http,
        LockRank::IssueBoard,
        LockRank::Memo,
        LockRank::FrameChannels,
        LockRank::Settings,
        LockRank::Ctx,
        LockRank::FrameHub,
    ];

    /// 对应的字段名（报错与锁序表共用）。
    #[must_use]
    pub fn field(self) -> &'static str {
        match self {
            LockRank::SettingsSerial => "settings_serial",
            LockRank::SettingsIo => "settings_io",
            LockRank::Broadcaster => "broadcast",
            #[cfg(test)]
            LockRank::Engine => "engine",
            LockRank::DeckLib => "deck_lib",
            LockRank::QualityIo => "quality_io",
            LockRank::Quality => "quality",
            LockRank::Archetypes => "archetypes",
            LockRank::Art => "art",
            LockRank::Official => "official",
            LockRank::Http => "http",
            LockRank::IssueBoard => "issue_board",
            LockRank::Memo => "memo",
            LockRank::FrameChannels => "frame_channels",
            LockRank::Settings => "settings",
            LockRank::Ctx => "ctx",
            LockRank::FrameHub => "frame_hub",
        }
    }
}

#[cfg(debug_assertions)]
thread_local! {
    /// 本线程当前持有的秩（按取得顺序；放锁顺序可以不同）。
    static HELD: std::cell::RefCell<Vec<LockRank>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// 本线程此刻持着的秩（测试断言「IO 时不持某把锁」用，C1-06）。
#[cfg(all(test, debug_assertions))]
pub(crate) fn held_ranks() -> Vec<LockRank> {
    HELD.with(|held| held.borrow().clone())
}

/// release 构建不记账：恒为空。
#[cfg(all(test, not(debug_assertions)))]
pub(crate) fn held_ranks() -> Vec<LockRank> {
    Vec::new()
}

/// 一次登记：取锁之前检查并入账，析构时销账。
struct RankToken {
    #[cfg(debug_assertions)]
    rank: LockRank,
}

impl RankToken {
    /// 取 `rank` 之前调用。debug 构建里反序（含同秩重入）直接 panic。
    fn acquire(rank: LockRank) -> Self {
        #[cfg(debug_assertions)]
        HELD.with(|held| {
            let mut held = held.borrow_mut();
            let top = held.iter().copied().max();
            if top.is_some_and(|top| top >= rank) {
                let names: Vec<&str> = held.iter().map(|r| r.field()).collect();
                drop(held);
                panic!(
                    "[lock-order] 反序取锁：持着 {names:?} 时再取 `{}`（锁序即 `LockRank` 的声明顺序；A2-04 / C1-02）",
                    rank.field()
                );
            }
            held.push(rank);
        });
        #[cfg(not(debug_assertions))]
        let _ = rank;
        RankToken {
            #[cfg(debug_assertions)]
            rank,
        }
    }
}

impl Drop for RankToken {
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        let _ = HELD.try_with(|held| {
            let mut held = held.borrow_mut();
            if let Some(i) = held.iter().rposition(|r| *r == self.rank) {
                held.remove(i);
            }
        });
    }
}

/// 带秩的锁守卫。字段按声明顺序析构：**先放锁、再销账**。
pub struct Ranked<G> {
    guard: G,
    _token: RankToken,
}

impl<G> fmt::Debug for Ranked<G> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Ranked")
    }
}

impl<G: Deref> Deref for Ranked<G> {
    type Target = G::Target;
    fn deref(&self) -> &G::Target {
        &self.guard
    }
}

impl<G: DerefMut> DerefMut for Ranked<G> {
    fn deref_mut(&mut self) -> &mut G::Target {
        &mut self.guard
    }
}

/// 带秩的互斥锁。毒化时继续用既有数据（与 [`crate::context::AppContext::with`] 同口径），
/// 同时清掉毒化标记：同一次毒化只记一条 error。
pub struct OrderedMutex<T> {
    rank: LockRank,
    inner: Mutex<T>,
}

impl<T> OrderedMutex<T> {
    #[must_use]
    pub const fn new(rank: LockRank, value: T) -> Self {
        Self {
            rank,
            inner: Mutex::new(value),
        }
    }

    /// 探测此刻是否有人持着这把锁（测试断言「IO 时不持某把锁」用）：不记秩，拿得到就立刻放。
    #[cfg(test)]
    pub(crate) fn is_held(&self) -> bool {
        self.inner.try_lock().is_err()
    }

    pub fn lock(&self) -> Ranked<MutexGuard<'_, T>> {
        let token = RankToken::acquire(self.rank);
        let guard = self.inner.lock().unwrap_or_else(|p| {
            self.inner.clear_poison();
            note_poison_recovered(self.rank, "互斥锁");
            p.into_inner()
        });
        Ranked {
            guard,
            _token: token,
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for OrderedMutex<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OrderedMutex")
            .field("rank", &self.rank)
            .field("inner", &self.inner)
            .finish()
    }
}

/// 带秩的读写锁。毒化时继续用既有数据并清掉毒化标记（同 [`OrderedMutex`]）。
pub struct OrderedRwLock<T> {
    rank: LockRank,
    inner: RwLock<T>,
}

impl<T> OrderedRwLock<T> {
    #[must_use]
    pub const fn new(rank: LockRank, value: T) -> Self {
        Self {
            rank,
            inner: RwLock::new(value),
        }
    }

    pub fn read(&self) -> Ranked<RwLockReadGuard<'_, T>> {
        read_ranked(&self.inner, self.rank)
    }

    pub fn write(&self) -> Ranked<RwLockWriteGuard<'_, T>> {
        write_ranked(&self.inner, self.rank)
    }
}

impl<T: fmt::Debug> fmt::Debug for OrderedRwLock<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OrderedRwLock")
            .field("rank", &self.rank)
            .field("inner", &self.inner)
            .finish()
    }
}

/// OrderedRwLock 的取锁实现：先记账，再等待锁。
fn read_ranked<T>(lock: &RwLock<T>, rank: LockRank) -> Ranked<RwLockReadGuard<'_, T>> {
    let token = RankToken::acquire(rank);
    let guard = lock.read().unwrap_or_else(|p| {
        lock.clear_poison();
        note_poison_recovered(rank, "读写锁");
        p.into_inner()
    });
    Ranked {
        guard,
        _token: token,
    }
}

/// 同上，写锁。
fn write_ranked<T>(lock: &RwLock<T>, rank: LockRank) -> Ranked<RwLockWriteGuard<'_, T>> {
    let token = RankToken::acquire(rank);
    let guard = lock.write().unwrap_or_else(|p| {
        lock.clear_poison();
        note_poison_recovered(rank, "读写锁");
        p.into_inner()
    });
    Ranked {
        guard,
        _token: token,
    }
}

/// 从毒化里恢复的那一次（调用方已清掉标记，之后再取就是正常的锁）：前缀用锁名，带秩锁不只在存储层。
fn note_poison_recovered(rank: LockRank, kind: &str) {
    tracing::error!(
        "[{}] {kind}曾被 panic 毒化：已清除毒化标记，继续使用既有数据",
        rank.field()
    );
}

#[cfg(test)]
mod tests {
    use super::{LockRank, OrderedMutex, OrderedRwLock};

    #[test]
    fn ranks_follow_declaration_order_and_fields_are_unique() {
        for pair in LockRank::ALL.windows(2) {
            assert!(pair[0] < pair[1], "{:?} 应排在 {:?} 之前", pair[0], pair[1]);
        }
        let mut fields: Vec<&str> = LockRank::ALL.iter().map(|r| r.field()).collect();
        fields.sort_unstable();
        fields.dedup();
        assert_eq!(fields.len(), LockRank::ALL.len(), "每把锁各有一个字段名");
    }

    #[test]
    fn ascending_acquisition_is_fine_and_release_order_is_free() {
        let a = OrderedMutex::new(LockRank::Engine, 1);
        let b = OrderedRwLock::new(LockRank::Archetypes, 2);
        let c = OrderedMutex::new(LockRank::Memo, 3);
        let ga = a.lock();
        let gb = b.read();
        drop(ga); // 先放秩小的也行
        let gc = c.lock();
        assert_eq!(*gb + *gc, 5);
        drop(gc);
        drop(gb);
        // 全放完之后从头再来
        let _ga = a.lock();
        let _gb = b.write();
    }

    /// TD-E-05：毒化之后第一次取锁就清掉标记，数据照用；之后再取是正常的锁，不再每次都记 error。
    #[test]
    fn poisoned_locks_recover_once_and_clear_the_flag() {
        use std::sync::Arc;
        let m = Arc::new(OrderedMutex::new(LockRank::Memo, 1_u32));
        let rw = Arc::new(OrderedRwLock::new(LockRank::Archetypes, 1_u32));
        let (m2, rw2) = (Arc::clone(&m), Arc::clone(&rw));
        let joined = std::thread::spawn(move || {
            let _w = rw2.write();
            let _g = m2.lock();
            panic!("持锁期间 panic");
        })
        .join();
        assert!(joined.is_err());
        assert!(
            m.inner.is_poisoned() && rw.inner.is_poisoned(),
            "夹具：两把锁都已毒化"
        );
        *m.lock() += 1;
        assert_eq!(*rw.read(), 1);
        assert!(!m.inner.is_poisoned(), "互斥锁恢复时清掉标记");
        assert!(!rw.inner.is_poisoned(), "读写锁恢复时清掉标记");
        assert_eq!(*m.lock(), 2, "数据照用");
    }

    /// 以下三条只在 debug 构建里成立（release 构建记账编译掉）。
    #[cfg(debug_assertions)]
    #[test]
    fn descending_acquisition_panics_before_blocking() {
        let memo = OrderedMutex::new(LockRank::Memo, ());
        let state = OrderedRwLock::new(LockRank::Archetypes, ());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _m = memo.lock();
            let _s = state.read(); // memo 是叶子：持着它读 archetypes = A2-04 的那条反序
        }));
        let msg = r
            .expect_err("持 memo 再取 archetypes 必须报反序")
            .downcast::<String>()
            .map(|s| *s)
            .unwrap_or_default();
        assert!(msg.contains("archetypes") && msg.contains("memo"), "{msg}");
        // 展开时守卫都析构了：记账复原，正序照常可取
        let _s = state.read();
        let _m = memo.lock();
    }

    /// w0-channel：状态流订阅表排在广播锁与全部存储锁之后、`Ctx` 之前——投递（持广播锁）取它是正序，
    /// `Ctx` 锁内取它是反序。
    #[test]
    fn frame_channels_rank_sits_after_the_stores_and_before_ctx() {
        assert!(LockRank::Broadcaster < LockRank::FrameChannels);
        assert!(LockRank::Engine < LockRank::FrameChannels);
        assert!(LockRank::Memo < LockRank::FrameChannels);
        assert!(LockRank::FrameChannels < LockRank::Ctx);
        assert!(LockRank::FrameChannels < LockRank::FrameHub);
        assert_eq!(LockRank::FrameChannels.field(), "frame_channels");
    }

    #[cfg(debug_assertions)]
    #[test]
    fn frame_channels_under_ctx_panics_but_under_broadcast_is_fine() {
        let broadcast = OrderedMutex::new(LockRank::Broadcaster, ());
        let table = OrderedMutex::new(LockRank::FrameChannels, ());
        let ctx = OrderedMutex::new(LockRank::Ctx, ());
        {
            let _b = broadcast.lock();
            let _t = table.lock(); // 投递：广播锁 → 订阅表（正序）
        }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _c = ctx.lock();
            let _t = table.lock(); // `Ctx` 是叶子：锁内不得碰订阅表
        }));
        let msg = r
            .expect_err("持 Ctx 再取订阅表必须报反序")
            .downcast::<String>()
            .map(|s| *s)
            .unwrap_or_default();
        assert!(
            msg.contains("frame_channels") && msg.contains("ctx"),
            "{msg}"
        );
        // 展开时守卫都析构了：正序照常可取
        let _t = table.lock();
        let _c = ctx.lock();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn same_rank_reentry_panics() {
        let state = OrderedRwLock::new(LockRank::Archetypes, ());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _a = state.read();
            let _b = state.read(); // 递归读锁：有写者排队时自锁
        }));
        assert!(r.is_err(), "同秩重入必须报出来");
        let _again = state.write();
    }

    #[cfg(debug_assertions)]
    #[test]
    fn a_still_held_higher_rank_blocks_lower_ranks_after_partial_release() {
        let matches = OrderedMutex::new(LockRank::Engine, ());
        let decks = OrderedMutex::new(LockRank::DeckLib, ());
        let state = OrderedRwLock::new(LockRank::Archetypes, ());
        let gm = matches.lock();
        let gs = state.read();
        drop(gm);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _a = decks.lock(); // archetypes 还持着
        }));
        assert!(r.is_err(), "持着 archetypes 时取 deck_lib 仍是反序");
        drop(gs);
        let _a = decks.lock();
    }
}
