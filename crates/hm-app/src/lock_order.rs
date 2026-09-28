//! 存储层锁序的调试期断言（A2-04 = C1-02）。
//!
//! [`crate::stores::Stores`] 有 24 把锁（IR2-H-03 加了竞技场落盘闸），外加 `AppContext` 上的六把（IR2-A-08：设置命令串行闸、
//! 广播锁、引擎槽排在最前；`Ctx` 与 FrameHub 发布槽是排在最后的叶子；w0-channel 的状态流 Channel
//! 订阅表排在全部存储锁之后、`Ctx` 之前），锁序表在 `stores.rs` 模块头 §3。其余小锁（窗口几何缓存、
//! 补建闸门、壳层状态、渲染层日志闸、设置到达序等）都是「只读 / 只换、持锁不取任何锁」的叶子，不进秩系统。锁序只靠注释约束时，
//! 两处反序（memo ↔ cloud_state、cards ↔ cloud_state）各自潜伏了一个三方 / 四方死锁：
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

/// `Stores` 各锁（外加 `AppContext` 上的六把）的秩：**声明顺序即取锁顺序**（先上后下），
/// 跨锁嵌套只许自上而下。
///
/// 每条嵌套边的出处见 `stores.rs` 模块头 §3 的锁序表。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LockRank {
    /// 设置类命令的串行闸（`AppContext::settings_serial`，AR-01；IR2-A-08 入秩）：持着它跑设置副作用，
    /// 其中 `StreamerFlush` 同步推帧（→ 广播锁 → 存储 / 引擎 / `Ctx`）
    SettingsSerial,
    /// 广播水位 + 串行化锁（`AppContext::broadcast`，AR-14；IR2-A-08 入秩）：帧装配持着它采数据面
    /// （全部存储锁）、引擎、`Ctx`、FrameHub；**持着任何存储锁 / 引擎 / `Ctx` 都不得取它**
    Broadcaster,
    /// 对局引擎（S5：[`crate::engine_host::EngineHost`] 的槽，在 `AppContext` 上、不在 `Stores` 里）：
    /// Tracker 持着它经桥取 `quality` / `archetypes`；**持着任何存储锁都不得取它**
    Engine,
    /// 卡库加载者互斥：持着它进 `cards` 写锁（hm-data 的分段加载）
    CardsLoadGate,
    Matches,
    /// `pending-matches.json` 的 spill 文件
    Spill,
    /// 落库重试队列
    Queue,
    /// 侧车补录队列
    SidecarEnrich,
    /// 内存侧车牌集的去重状态（C1-10）：持着它取 `arena`，有变化时再取 `arena_frame_stats` 发布快照
    ArenaMemDeck,
    /// 竞技场档案的落盘串行闸（IR2-H-03）：持着它短持 `arena` 取快照、锁外写盘、再短持 `arena` 记账
    ArenaIo,
    /// 持 `arena` 时 `ArenaStore` 经稀有度桥读 `cards`
    Arena,
    DeckLib,
    /// 品质档案的落盘串行闸（C1-06）：持着它短持 `quality` 取作业、锁外写盘、再短持 `quality` 记账
    QualityIo,
    Quality,
    /// 工作卡库；构建竞技场轮次行 / 三选一时持着它读 `cloud_state`
    Cards,
    /// 不可变卡库快照的槽位（只在换 `Arc` 时短持）
    CardsRo,
    /// 云统计开关 / 切片 / 代际：持着它提交一轮（→ `cloud` / `cloud_state` / `meta`）
    CloudConfig,
    Meta,
    /// `cloud_shard` 持着它读 `cloud_state`
    Archetypes,
    /// 云统计服务本体
    Cloud,
    CloudState,
    Art,
    Official,
    /// 取数客户端槽位（只在换 `Arc` 时短持）
    Http,
    /// 侧车牌集帧计数的已发布快照（C1-10）：**叶子**，只存 / 取
    ArenaFrameStats,
    /// 存档问题快照（B4-02）：**叶子**，只存 / 取
    IssueBoard,
    /// 分片记忆化：**叶子**，持着它不得再取任何锁（构建一律在锁外）
    Memo,
    /// 状态流的每窗 Channel 订阅表（`AppContext::frame_channels`，w0-channel）：投递时持着广播锁取它
    /// （正序），订阅 / 摘除时不持任何锁；**持着它只做 Channel 投递 / 换表项，不取任何带秩锁**。
    /// 排在 `Ctx` 之前：`Ctx` 锁内碰订阅表在 debug 构建当场报反序
    FrameChannels,
    /// `AppContext` 的大锁（`Ctx`；IR2-A-08 入秩）：**叶子**——锁内不做 IO、不取任何存储锁 / 引擎 /
    /// 广播锁（设置到达序那把内部小锁除外，它不进秩系统）
    Ctx,
    /// FrameHub 的发布槽（[`crate::engine_host::FrameHub`]；IR2-A-08 入秩）：**叶子**，只换 / 克隆 `Arc`。
    /// 引擎锁内发布事实、`Ctx` 锁内读事实都是正序
    FrameHub,
}

impl LockRank {
    /// 全部秩，按取锁顺序。
    pub const ALL: [LockRank; 30] = [
        LockRank::SettingsSerial,
        LockRank::Broadcaster,
        LockRank::Engine,
        LockRank::CardsLoadGate,
        LockRank::Matches,
        LockRank::Spill,
        LockRank::Queue,
        LockRank::SidecarEnrich,
        LockRank::ArenaMemDeck,
        LockRank::ArenaIo,
        LockRank::Arena,
        LockRank::DeckLib,
        LockRank::QualityIo,
        LockRank::Quality,
        LockRank::Cards,
        LockRank::CardsRo,
        LockRank::CloudConfig,
        LockRank::Meta,
        LockRank::Archetypes,
        LockRank::Cloud,
        LockRank::CloudState,
        LockRank::Art,
        LockRank::Official,
        LockRank::Http,
        LockRank::ArenaFrameStats,
        LockRank::IssueBoard,
        LockRank::Memo,
        LockRank::FrameChannels,
        LockRank::Ctx,
        LockRank::FrameHub,
    ];

    /// 对应的字段名（报错与锁序表共用；`Stores` 之外的六把：`settings_serial` / `broadcast` /
    /// `engine` / `frame_channels` / `ctx`（`AppContext.inner`）/ `frame_hub`）。
    #[must_use]
    pub fn field(self) -> &'static str {
        match self {
            LockRank::SettingsSerial => "settings_serial",
            LockRank::Broadcaster => "broadcast",
            LockRank::Engine => "engine",
            LockRank::CardsLoadGate => "cards_load_gate",
            LockRank::Matches => "matches",
            LockRank::Spill => "spill",
            LockRank::Queue => "queue",
            LockRank::SidecarEnrich => "sidecar_enrich",
            LockRank::ArenaMemDeck => "arena_mem_deck",
            LockRank::ArenaIo => "arena_io",
            LockRank::Arena => "arena",
            LockRank::DeckLib => "deck_lib",
            LockRank::QualityIo => "quality_io",
            LockRank::Quality => "quality",
            LockRank::Cards => "cards",
            LockRank::CardsRo => "cards_ro",
            LockRank::CloudConfig => "cloud_config",
            LockRank::Meta => "meta",
            LockRank::Archetypes => "archetypes",
            LockRank::Cloud => "cloud",
            LockRank::CloudState => "cloud_state",
            LockRank::Art => "art",
            LockRank::Official => "official",
            LockRank::Http => "http",
            LockRank::ArenaFrameStats => "arena_frame_stats",
            LockRank::IssueBoard => "issue_board",
            LockRank::Memo => "memo",
            LockRank::FrameChannels => "frame_channels",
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
                    "[lock-order] 反序取锁：持着 {names:?} 时再取 `{}`（锁序见 stores.rs 模块头 §3；A2-04 / C1-02）",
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

/// 带秩的互斥锁。毒化时继续用既有数据（与 [`crate::context::AppContext::with`] 同口径）。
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
            tracing::error!(
                "[stores] 互斥锁 {} 曾被 panic 毒化，继续使用既有数据",
                self.rank.field()
            );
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

/// 带秩的读写锁。毒化时继续用既有数据。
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

/// 按 `rank` 记账地读一把裸 `RwLock`（工作卡库是 `Arc<RwLock<CardsDb>>`，与 hm-data 的
/// 分段加载、`ArenaStore` 的稀有度桥共用，不能换成 [`OrderedRwLock`]）。
pub fn read_ranked<T>(lock: &RwLock<T>, rank: LockRank) -> Ranked<RwLockReadGuard<'_, T>> {
    let token = RankToken::acquire(rank);
    let guard = lock.read().unwrap_or_else(|p| {
        tracing::error!(
            "[stores] 读锁 {} 曾被 panic 毒化，继续使用既有数据",
            rank.field()
        );
        p.into_inner()
    });
    Ranked {
        guard,
        _token: token,
    }
}

/// 同上，写锁。
pub fn write_ranked<T>(lock: &RwLock<T>, rank: LockRank) -> Ranked<RwLockWriteGuard<'_, T>> {
    let token = RankToken::acquire(rank);
    let guard = lock.write().unwrap_or_else(|p| {
        tracing::error!(
            "[stores] 写锁 {} 曾被 panic 毒化，继续使用既有数据",
            rank.field()
        );
        p.into_inner()
    });
    Ranked {
        guard,
        _token: token,
    }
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
        assert_eq!(LockRank::ALL.len(), 30);
    }

    /// 锁序表（`stores.rs` 模块头 §3）与 [`LockRank::ALL`] 逐项一致：改了一边另一边要跟上。
    #[test]
    fn stores_doc_table_matches_rank_order() {
        let src = include_str!("stores.rs");
        let header = src
            .split("<!-- lock-order:begin -->")
            .nth(1)
            .and_then(|s| s.split("<!-- lock-order:end -->").next())
            .expect("stores.rs 模块头要有锁序表（lock-order 标记）");
        let listed: Vec<&str> = header
            .lines()
            .filter_map(|l| {
                let cells: Vec<&str> = l.trim_start_matches("//!").split('|').collect();
                // | 秩 | `字段` | … |
                let field = cells.get(2)?.trim().trim_matches('`');
                cells.get(1)?.trim().parse::<u32>().ok().map(|_| field)
            })
            .collect();
        let expected: Vec<&str> = LockRank::ALL.iter().map(|r| r.field()).collect();
        assert_eq!(listed, expected, "锁序表与 LockRank 不一致");
    }

    #[test]
    fn ascending_acquisition_is_fine_and_release_order_is_free() {
        let a = OrderedMutex::new(LockRank::Matches, 1);
        let b = OrderedRwLock::new(LockRank::CloudState, 2);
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

    /// 以下三条只在 debug 构建里成立（release 构建记账编译掉）。
    #[cfg(debug_assertions)]
    #[test]
    fn descending_acquisition_panics_before_blocking() {
        let memo = OrderedMutex::new(LockRank::Memo, ());
        let state = OrderedRwLock::new(LockRank::CloudState, ());
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _m = memo.lock();
            let _s = state.read(); // memo 是叶子：持着它读 cloud_state = A2-04 的那条反序
        }));
        let msg = r
            .expect_err("持 memo 再取 cloud_state 必须报反序")
            .downcast::<String>()
            .map(|s| *s)
            .unwrap_or_default();
        assert!(msg.contains("cloud_state") && msg.contains("memo"), "{msg}");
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
        let state = OrderedRwLock::new(LockRank::CloudState, ());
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
        let matches = OrderedMutex::new(LockRank::Matches, ());
        let arena = OrderedMutex::new(LockRank::Arena, ());
        let state = OrderedRwLock::new(LockRank::CloudState, ());
        let gm = matches.lock();
        let gs = state.read();
        drop(gm);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _a = arena.lock(); // cloud_state 还持着
        }));
        assert!(r.is_err(), "持着 cloud_state 时取 arena 仍是反序");
        drop(gs);
        let _a = arena.lock();
    }
}
