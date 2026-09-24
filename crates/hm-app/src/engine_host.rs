//! 引擎宿主（S5 / D-3：[`Engine`] 移出 `Ctx`；C1-09：编排层可测）。
//!
//! # 为什么
//!
//! 对局引擎原先住在 `Ctx` 那把大锁里：实时喂行（p95 4 ms、开局那一窗 14 ms）、追赶期 64 KiB
//! 分块、帧装配的 12 个 VM 都在 `Ctx` 内做，16 ms 的穿透轮询、150 ms 的跟窗、托盘与设置命令
//! 全排在它后面（C1 报告 §2.3）。读一个 `in_game` / `scene` 也要进这把锁，
//! 于是 OBS 调和、HTTP 覆盖页、悬浮层显隐都在等喂行。
//!
//! # 现在
//!
//! - **单写者**：引擎住在本模块的一把带秩锁里（[`LockRank::Engine`]，锁序第一），与 `Ctx` 无关。
//!   写入口只有 [`EngineHost::with`]（喂行 / 定时器 / 内存帧 / IPC / 落库链取走）；只读的整段查询走
//!   同一把锁的 [`EngineHost::read`]。
//! - **发布快照（FrameHub）**：每次 `with` 写完，在锁内算一份小的 [`EngineFacts`]（场景、对局中、
//!   我方回合、结果、三选一、战棋判据、卡组码、BattleTag、竞技场键、游戏 build），整份换进发布槽；
//!   每次帧装配再发布一份 [`GameFrame`]（叠查表之前的 `deck`）。读者（悬浮层显隐、OBS、HTTP 覆盖页、
//!   战棋榜、热键、剪贴板、补丁日自检、回合提醒）只克隆一个 `Arc`：**不取 `Ctx` 锁，也不等引擎锁**。
//! - **修订号**：每次 `with` 递增。帧装配在广播锁内先采引擎、再进 `Ctx` 取 seq，
//!   所以 seq 更大的帧，引擎修订号不会更小——seq 的先后跟着引擎发布的先后走（AR-14 的口径不变）。
//!
//! # 锁序
//!
//! - 帧装配：广播锁 → 引擎 → `Ctx`，后两段**依次**取、不嵌套（[`crate::app::serial_frame`]）；
//! - 引擎 → `quality` / `archetypes`：Tracker 经 `QualityBridge` / `ArchetypeBridge` 查品质与原型；
//! - **持着任何存储锁都不得取引擎**（debug 构建由 [`crate::lock_order`] 断言）；引擎锁内不得进 `Ctx`；
//! - 发布槽是叶子：只换 / 克隆 `Arc`，持着它不取任何锁。
//!
//! # 迁移期适配
//!
//! `Ctx::tracker` 仍是**同一个**宿主的句柄。旧写法 `c.tracker.scene()` / `.in_game()` /
//! `.deck_code()` / `.import_deck(..)` / `.state_snapshot()` / `.as_engine().and_then(..)` /
//! `.as_engine_mut().map(..)` 照样编得过（本类型上标「迁移期」的方法），其他包在旧形状上写的新代码
//! 合并后不必改就能编。但经 `Ctx` 句柄取引擎锁就是 `Ctx` → 引擎的嵌套：新代码一律在 `Ctx` 锁外用
//! [`crate::context::AppContext::engine`]。本仓库的生产代码已全部迁走，只剩测试夹具经 `Ctx` 取。
//!
//! # 与 D-3 目标形态的差距
//!
//! 计划里的「专用线程 + `EngineCmd` 消息」没有做：写入口已经收成 [`EngineHost::with`] 一处，
//! 换成线程只动本模块；而在不能编译、不能真机回归的前提下改线程模型风险太高
//! （改进计划 §4.3 S5 自评「中–高」）。锁换成了引擎自己的一把，读者走发布快照，
//! 可观察的收益（`Ctx` 不再等喂行、读者不取锁、seq 随引擎发布序）已经拿到。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use hm_core::types::{AppState, ArenaMode, DeckVM};

use crate::engine::Engine;
use crate::lock_order::{LockRank, OrderedMutex, OrderedRwLock};

/* ─────────────────────────── 发布槽 ─────────────────────────── */

/// 发布槽：写者整份换新，读者克隆一个 `Arc`（FrameHub 的积木）。
///
/// 读写锁只护着一个指针：持锁时间是一次 `Arc` 克隆 / 替换。**叶子**，持着它不取任何别的锁；
/// IR2-A-08 起带秩（[`LockRank::FrameHub`]，锁序最后）：引擎锁内发布、`Ctx` 锁内读都是正序，
/// 持着它再取任何锁在 debug 构建里当场报出。
#[derive(Debug)]
pub struct Published<T> {
    slot: OrderedRwLock<Arc<T>>,
}

impl<T> Published<T> {
    #[must_use]
    pub fn new(value: T) -> Self {
        Self {
            slot: OrderedRwLock::new(LockRank::FrameHub, Arc::new(value)),
        }
    }

    /// 当前值。
    #[must_use]
    pub fn load(&self) -> Arc<T> {
        Arc::clone(&self.slot.read())
    }

    /// 整份换新。
    pub fn store(&self, value: T) {
        *self.slot.write() = Arc::new(value);
    }
}

impl<T: Default> Default for Published<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

/* ─────────────────────────── 引擎事实 ─────────────────────────── */

/// 引擎每次写完发布的一份小快照（S5）。读者要的都是这几项，不值得为它们取引擎锁。
///
/// 全部是「引擎状态的纯函数」：只在引擎被写（[`EngineHost::with`]）之后才会变，
/// 所以发布之后、下一次写之前，它与引擎逐项一致。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct EngineFacts {
    /// 引擎已装配（`false` = 冷启动装配前 / `--replay` 借出期间）
    pub installed: bool,
    /// 发布时的引擎修订号（[`EngineHost::revision`]）
    pub revision: u64,
    /// `LoadingScreen` 的当前场景
    pub scene: Option<String>,
    /// 对局进行中（悬浮层显隐 / OBS 开录 / 「等新对局」闩）
    pub in_game: bool,
    /// 对局中且轮到我方（任务栏闪烁）
    pub my_turn: bool,
    /// 本局已有结果（OBS 停录，C1-05）
    pub game_has_result: bool,
    /// 内存侧车读到三选一候选（悬浮层显隐的 `arena_drafting`）
    pub arena_has_draft_choices: bool,
    /// 战棋局（战棋榜循环判据之一）
    pub bg_mode: bool,
    /// `game.gameType`（战棋榜循环判据之二；Duo 取 Duo 榜）
    pub game_type: Option<String>,
    /// 当前卡组码（热键「下一套」、剪贴板监听）
    pub deck_code: Option<String>,
    /// 本地玩家 BattleTag
    pub local_player_name: Option<String>,
    /// 竞技场对局的（模式, 我方职业）：`metaStats` 叠竞技场胜率的键（C2-04）
    pub arena_meta_keys: Option<(ArenaMode, Option<String>)>,
    /// 内存侧车那一帧的三选一候选 / 礼包子卡 / 礼包弹层（`hs.arenaOffer` 的入参）
    pub arena_choices: Option<Vec<String>>,
    pub arena_packages: Option<Vec<Vec<String>>>,
    pub arena_package_popup: Option<Vec<String>>,
    /// 最近一局的游戏客户端 build（补丁日自检，B2-09）
    pub build_number: Option<i64>,
}

impl EngineFacts {
    fn of(engine: &Engine, revision: u64) -> Self {
        let (bg_mode, game_type) = engine.bg_leaderboard_probe();
        let mem = engine.mem_reader();
        EngineFacts {
            installed: true,
            revision,
            scene: engine.scene(),
            in_game: engine.in_game(),
            my_turn: engine.my_turn(),
            game_has_result: engine.game_has_result(),
            arena_has_draft_choices: engine.arena_has_draft_choices(),
            bg_mode,
            game_type,
            deck_code: engine.deck_code(),
            local_player_name: engine.local_player_name(),
            arena_meta_keys: engine.arena_meta_keys(),
            arena_choices: mem.and_then(|m| m.arena_choices.clone()),
            arena_packages: mem.and_then(|m| m.arena_packages.clone()),
            arena_package_popup: mem.and_then(|m| m.arena_package_popup.clone()),
            build_number: engine.tracker().cs.meta.build_number,
        }
    }

    /// 战棋榜循环的两个判据（与 [`Engine::bg_leaderboard_probe`] 同口径）。
    #[must_use]
    pub fn bg_leaderboard_probe(&self) -> (bool, Option<String>) {
        (self.bg_mode, self.game_type.clone())
    }
}

/// 每次帧装配发布的一份（S5：「最近一帧」）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GameFrame {
    /// 这一帧的 `AppState.seq`；0 = 还没有装配过任何一帧
    pub seq: i64,
    /// 装配时的引擎修订号（seq 更大的帧不会更小）
    pub engine_revision: u64,
    /// 叠查表（`record`）与脱敏之前的 `deck`：与 [`Engine::deck_vm`] 同一份（C1-05）
    pub deck: Option<DeckVM>,
}

/// 最近一次发布的引擎事实与帧（S5 / D-3 的 FrameHub）。
#[derive(Debug, Default)]
pub struct FrameHub {
    facts: Published<EngineFacts>,
    frame: Published<GameFrame>,
}

/* ─────────────────────────── 宿主 ─────────────────────────── */

/// 引擎宿主：单写者的引擎槽 + FrameHub + 修订号（见模块头）。
#[derive(Debug)]
pub struct EngineHost {
    slot: OrderedMutex<Option<Engine>>,
    revision: AtomicU64,
    hub: FrameHub,
}

impl Default for EngineHost {
    fn default() -> Self {
        Self::new()
    }
}

/// 迁移期适配里「引擎不在」的导入结论（旧 `StubTracker` 同口径）。
fn unavailable() -> Option<String> {
    Some("unavailable".to_string())
}

impl EngineHost {
    /// 空宿主（引擎由 `app::install_engine` 随后装上）。
    #[must_use]
    pub fn new() -> Self {
        Self {
            slot: OrderedMutex::new(LockRank::Engine, None),
            revision: AtomicU64::new(0),
            hub: FrameHub::default(),
        }
    }

    /// 同 [`EngineHost::new`]，包成 `Arc`（`AppContext` 与 `Ctx::tracker` 共持同一个）。
    #[must_use]
    pub fn shared() -> Arc<Self> {
        Arc::new(Self::new())
    }

    fn bump(&self) -> u64 {
        self.revision.fetch_add(1, Ordering::AcqRel) + 1
    }

    /// 装上（或换掉）引擎，并发布一份事实。
    pub fn install(&self, engine: Engine) {
        let mut slot = self.slot.lock();
        let revision = self.bump();
        self.hub.facts.store(EngineFacts::of(&engine, revision));
        *slot = Some(engine);
    }

    /// 借出引擎（`--replay` 在锁外整份重放，重放完 [`EngineHost::install`] 放回）。
    /// 借出期间事实发布为「未装配」。
    pub fn take(&self) -> Option<Engine> {
        let mut slot = self.slot.lock();
        let engine = slot.take();
        let revision = self.bump();
        self.hub.facts.store(EngineFacts {
            revision,
            ..EngineFacts::default()
        });
        engine
    }

    /// 引擎已装配（读发布快照，不取锁）。
    #[must_use]
    pub fn is_installed(&self) -> bool {
        self.facts().installed
    }

    /// 写引擎（唯一的写入口）。未装配时返回 `None`、不调 `f`。
    ///
    /// **闭包里只做纯内存运算**：持着引擎锁，不得进 `Ctx`、不得取存储锁（Tracker 经桥查品质 /
    /// 原型除外，那两把排在引擎之后）、不得 emit / 动窗口。写完在锁内发布一份 [`EngineFacts`]。
    pub fn with<R>(&self, f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
        self.with_revision(f).map(|(out, _)| out)
    }

    /// 同 [`EngineHost::with`]，另交回这次写入之后的修订号（帧装配据此标注本帧的引擎版本）。
    pub fn with_revision<R>(&self, f: impl FnOnce(&mut Engine) -> R) -> Option<(R, u64)> {
        let mut slot = self.slot.lock();
        let engine = slot.as_mut()?;
        let out = f(&mut *engine);
        let revision = self.bump();
        self.hub.facts.store(EngineFacts::of(engine, revision));
        Some((out, revision))
    }

    /// 只读地借引擎（同一把锁，不发布、不改修订号）。未装配时 `None`。
    pub fn read<R>(&self, f: impl FnOnce(&Engine) -> R) -> Option<R> {
        let slot = self.slot.lock();
        slot.as_ref().map(f)
    }

    /// 当前修订号（每次写入 +1）。
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    /// 最近一次发布的引擎事实（**不取锁**）。
    #[must_use]
    pub fn facts(&self) -> Arc<EngineFacts> {
        self.hub.facts.load()
    }

    /// 发布一帧（[`crate::app::serial_frame`] 在广播锁内调）。
    pub fn publish_frame(&self, frame: GameFrame) {
        self.hub.frame.store(frame);
    }

    /// 最近一次发布的帧（**不取锁**；还没装配过任何一帧时 `seq == 0`）。
    #[must_use]
    pub fn last_frame(&self) -> Arc<GameFrame> {
        self.hub.frame.load()
    }

    /// HTTP 覆盖页 / Twitch `!deck` 要的卡组（C1-05 + S5：读最近一帧，**不取引擎锁**）。
    ///
    /// 帧在每次状态变化后 80 ms 内就会重装一次（广播去抖），覆盖页 2 s 轮询一次，
    /// 这点滞后看不出来。还没装配过任何一帧（启动最早那一刻）时现算一次。
    #[must_use]
    pub fn latest_deck_vm(&self) -> Option<DeckVM> {
        let frame = self.last_frame();
        if frame.seq > 0 {
            return frame.deck.clone();
        }
        self.read(Engine::deck_vm).flatten()
    }

    /* ─────── 迁移期薄适配：旧 `TrackerLike` 的同名方法（WP-2B 之后清理） ─────── */

    /// 迁移期：当前场景（读发布快照）。
    #[must_use]
    pub fn scene(&self) -> Option<String> {
        self.facts().scene.clone()
    }

    /// 迁移期：是否在对局中（读发布快照）。
    #[must_use]
    pub fn in_game(&self) -> bool {
        self.facts().in_game
    }

    /// 迁移期：当前卡组码（读发布快照）。
    #[must_use]
    pub fn deck_code(&self) -> Option<String> {
        self.facts().deck_code.clone()
    }

    /// 迁移期：本地玩家 BattleTag（读发布快照）。
    #[must_use]
    pub fn local_player_name(&self) -> Option<String> {
        self.facts().local_player_name.clone()
    }

    /// 迁移期：整份对局态快照（取引擎锁；未装配时是空快照）。
    #[must_use]
    pub fn state_snapshot(&self) -> AppState {
        self.with(Engine::state_snapshot).unwrap_or_default()
    }

    /// 手动导入卡组；返回错误串（`None` = 成功），与 TS `importDeck` 同形。未装配时 `unavailable`。
    #[must_use]
    pub fn import_deck(&self, text: &str) -> Option<String> {
        self.with(|e| e.import_deck(text))
            .unwrap_or_else(unavailable)
    }

    /// 手动导入对手卡组（同上）。
    #[must_use]
    pub fn import_opponent_deck(&self, text: &str) -> Option<String> {
        self.with(|e| e.import_opponent_deck(text))
            .unwrap_or_else(unavailable)
    }

    /// 清掉手动卡组，回到自动识别。
    pub fn clear_manual_deck(&self) {
        let _ = self.with(Engine::clear_manual_deck);
    }

    /// 清掉手动导入的对手卡组。
    pub fn clear_opponent_deck(&self) {
        let _ = self.with(Engine::clear_opponent_deck);
    }

    /// 悬浮层点掉 / 点亮一条奥秘。
    pub fn toggle_secret(&self, card_id: &str) {
        let _ = self.with(|e| e.toggle_secret(card_id));
    }

    /// 迁移期：旧 `c.tracker.as_engine()`（`Option<&Engine>` 的组合子形状，取引擎锁）。
    #[must_use]
    pub fn as_engine(&self) -> EngineRead<'_> {
        EngineRead(self)
    }

    /// 迁移期：旧 `c.tracker.as_engine_mut()`（`Option<&mut Engine>` 的组合子形状，取引擎锁）。
    #[must_use]
    pub fn as_engine_mut(&self) -> EngineWrite<'_> {
        EngineWrite(self)
    }
}

/// 迁移期：旧 `as_engine()` 返回的 `Option<&Engine>` 上常用的几个组合子。
///
/// 闭包返回值不能借用引擎（锁在组合子里就放掉了）：`and_then(Engine::mem_reader)` 这种返回引用的
/// 写法编不过，改成 `and_then(|e| e.mem_reader().cloned())`。
#[derive(Debug, Clone, Copy)]
pub struct EngineRead<'a>(&'a EngineHost);

impl EngineRead<'_> {
    pub fn map<R>(self, f: impl FnOnce(&Engine) -> R) -> Option<R> {
        self.0.read(f)
    }

    pub fn and_then<R>(self, f: impl FnOnce(&Engine) -> Option<R>) -> Option<R> {
        self.0.read(f).flatten()
    }

    pub fn is_some_and(self, f: impl FnOnce(&Engine) -> bool) -> bool {
        self.0.read(f).unwrap_or(false)
    }

    #[must_use]
    pub fn is_some(self) -> bool {
        self.0.is_installed()
    }
}

/// 迁移期：旧 `as_engine_mut()` 返回的 `Option<&mut Engine>` 上常用的几个组合子（经 [`EngineHost::with`]，
/// 写完照常发布事实）。`if let Some(e) = c.tracker.as_engine_mut()` 这种写法编不过，改成
/// `ctx.engine().with(|e| ..)`。
#[derive(Debug, Clone, Copy)]
pub struct EngineWrite<'a>(&'a EngineHost);

impl EngineWrite<'_> {
    pub fn map<R>(self, f: impl FnOnce(&mut Engine) -> R) -> Option<R> {
        self.0.with(f)
    }

    pub fn and_then<R>(self, f: impl FnOnce(&mut Engine) -> Option<R>) -> Option<R> {
        self.0.with(f).flatten()
    }

    pub fn is_some_and(self, f: impl FnOnce(&mut Engine) -> bool) -> bool {
        self.0.with(f).unwrap_or(false)
    }

    #[must_use]
    pub fn is_some(self) -> bool {
        self.0.is_installed()
    }
}

#[cfg(test)]
mod tests {
    use super::{EngineHost, GameFrame};
    use std::sync::mpsc;
    use std::sync::Arc;
    use std::time::Duration;

    /// 引擎事实随每次写入发布：喂进真实日志开头一段后，读者看到的「对局中」「场景」与引擎一致；
    /// 修订号单调递增。
    #[test]
    fn facts_follow_every_write() {
        let host = EngineHost::new();
        assert!(!host.is_installed());
        assert!(host.with(|_| ()).is_none(), "未装配：不调闭包");
        host.install(crate::test_support::test_engine());
        let r0 = host.revision();
        assert!(host.is_installed());
        assert!(!host.facts().in_game);
        host.with(|e| e.feed_power(&crate::test_support::real_arena_log_head(400), false))
            .expect("已装配");
        let facts = host.facts();
        assert!(facts.in_game, "喂到开局之后发布「对局中」");
        assert_eq!(facts.in_game, host.read(|e| e.in_game()).expect("已装配"));
        assert_eq!(
            facts.deck_code,
            host.read(|e| e.deck_code()).expect("已装配")
        );
        assert!(facts.revision > r0, "每次写入修订号递增");
        assert_eq!(facts.revision, host.revision());
        // 只读借用不发布、不改修订号
        let before = host.revision();
        let _ = host.read(|e| e.game_has_result());
        assert_eq!(host.revision(), before);
    }

    /// `--replay` 借出期间发布「未装配」；放回之后照常。
    #[test]
    fn take_and_install_publish_installed_state() {
        let host = EngineHost::new();
        host.install(crate::test_support::test_engine());
        let engine = host.take().expect("借出");
        assert!(!host.is_installed());
        assert!(host.with(|_| ()).is_none());
        assert_eq!(host.import_deck("AAEC"), Some("unavailable".to_string()));
        host.install(engine);
        assert!(host.is_installed());
    }

    /// S5：读者只读发布快照——引擎锁被长时间占着（喂一大块追赶日志）时，事实 / 最近一帧 /
    /// 迁移期的 `scene()` / `in_game()` 照样立即返回。
    #[test]
    fn snapshot_readers_never_wait_for_the_engine_lock() {
        let host = EngineHost::shared();
        host.install(crate::test_support::test_engine());
        host.publish_frame(GameFrame {
            seq: 3,
            engine_revision: host.revision(),
            deck: None,
        });
        let (entered, wait_entered) = mpsc::channel();
        let (release, wait_release) = mpsc::channel::<()>();
        let holder = {
            let host = Arc::clone(&host);
            std::thread::spawn(move || {
                host.with(|_| {
                    entered.send(()).expect("通知");
                    let _ = wait_release.recv_timeout(Duration::from_secs(5));
                })
            })
        };
        wait_entered.recv().expect("引擎锁已被占住");
        let reader = {
            let host = Arc::clone(&host);
            crate::test_support::within(Duration::from_secs(2), move || {
                (
                    host.facts().installed,
                    host.last_frame().seq,
                    host.in_game(),
                    host.scene(),
                    host.latest_deck_vm(),
                )
            })
        };
        release.send(()).expect("放行");
        holder.join().expect("持锁线程");
        let ((installed, seq, in_game, scene, deck), _) =
            reader.expect("读者被引擎锁挡住了（S5：读者只读发布快照）");
        assert!(installed);
        assert_eq!(seq, 3);
        assert!(!in_game);
        assert_eq!(scene, None);
        assert_eq!(deck, None, "有帧时读帧里的 deck，不现算");
    }

    /// 迁移期适配：旧 `as_engine()` / `as_engine_mut()` 的组合子形状照常可用（经宿主的锁）。
    #[test]
    fn legacy_combinators_forward_to_the_engine() {
        let host = EngineHost::new();
        assert!(!host.as_engine().is_some());
        assert_eq!(
            host.as_engine().and_then(crate::engine::Engine::deck_vm),
            None
        );
        host.install(crate::test_support::test_engine());
        assert!(host.as_engine().is_some());
        assert!(!host.as_engine().is_some_and(crate::engine::Engine::in_game));
        let rev = host.revision();
        assert!(host.as_engine_mut().map(|e| e.take_changed()).is_some());
        assert!(host.revision() > rev, "可写组合子走 with：发布事实");
    }
}
