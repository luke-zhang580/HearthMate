//! 进程内内存读取与跟窗（`memoryReader.ts` 的侧车管理 → 进程内线程，规格 §2.4）。
//!
//! Electron 版把 `HmReader.exe` 当子进程管（spawn / 握手 / 重启退避 / 帧解析）。
//! Tauri 版**不再需要那个进程**：`hm-memory` 同时提供 lib，跟窗与内存读取直接在
//! 进程内线程里跑，少一次进程间序列化、少一份 exe、少一套重启逻辑。
//! `HmReader.exe` 仍保留给外部工具（规格 §1）。
//!
//! 本模块负责的是**跟窗那一半**（`hsWindow` 帧）：
//!
//! - 150 ms 采样（[`crate::policy::HS_WINDOW_POLL_MS`]），[`hm_memory::WindowTracker`] 只在
//!   `present/frame/client/foreground/minimized/mode` 任一变化时返回 `Some`；
//! - 变化时换算成 DIP 存进 [`crate::context::Ctx::hs_window_vm`]，并按内容指纹缓存
//!   （M2：几何只在内容真变时重算）；指纹变了就 `broadcast()`（C1-12：状态页「请改无边框窗口」
//!   与对手手牌标记层「未跟窗」不能停在旧值等下一次无关广播）；
//! - 没变的那些拍只刷新新鲜度，`updatedAt` 按 [`HS_WINDOW_STAMP_BUCKET_MS`] 取整
//!   （C1-12：原样刷新的话热帧指纹每 150 ms 一变，广播去重整个失效）；
//! - 随后刷新悬浮层几何与显隐。
//!
//! 内存读取那一半（场景 / 段位 / 战棋分 / 竞技场候选 / 悬停卡 / 商店 / 部落）由
//! [`spawn_memory_reader`] 在**独立 OS 线程**里跑：`hm_memory` 的读是同步阻塞调用
//! （`ReadProcessMemory`），放进 tokio 会把工作线程钉住。它复用侧车自己的状态机
//! [`hm_memory::runner::App`]（附着 / 类表缓存 / 退避全在里面），只是把 `Frame`
//! 直接换算成 `hs.memReader` 而不是写 stdout —— 少一个进程、少一次 JSON 往返。
//!
//! # 两条采样线为什么分开
//!
//! | 线 | 节拍 | 产出 |
//! | --- | --- | --- |
//! | [`spawn_window_tracker`] | 150 ms（[`crate::policy::HS_WINDOW_POLL_MS`]） | `hs.hsWindow`（DIP）+ 悬浮层几何 |
//! | [`spawn_memory_reader`] | v1 节奏：疑点 5 s / 热态 200 ms / 有关键数据 1 s / 心跳 2 s | `hs.memReader`（**不含 hsWindow**） |
//!
//! TS 侧 `memStateForWire` 也是把 `hsWindow` 从 `memReader` 里删掉再上线的
//! （免得同一帧窗口出现两份、且一份是物理像素）。跟窗只需要 pid，不需要附着 mono，
//! 因此保持独立：炉石刚启动、mono 还没加载时悬浮层就已经能贴上去了。
//!
//! # 待真机复验（Windows）
//!
//! - 采样需要炉石进程 pid：`hm_memory::proc` 的进程枚举只在 Windows 上有实现；
//! - DPI 换算：`hs.hsWindow` 按炉石窗口自己的 DPI 换成 DIP（状态页 / 渲染层用）；悬浮层跟窗
//!   直接下发炉石客户区的物理像素（IR-D-23，见 [`crate::policy::overlay_placement`]），
//!   混合 DPI 多显示器下要在真机核对；
//! - 附着失败（权限 / 杀软）时按「读不到窗口」处理，悬浮层回落显示器工作区。

use indexmap::IndexMap;
use tauri::{AppHandle, Manager as _};

use crate::context::AppContext;
use crate::policy;

/// `hs.hsWindow.updatedAt` 的取整粒度（C1-12，同 `loopHealth.lastTickAt` 的做法）。
///
/// 新鲜度判定是 15 s（[`policy::HS_WINDOW_STALE_MS`]），取整后实际容忍 10–15 s，够用；
/// 而热帧指纹最多每 5 s 因它变一次。
pub const HS_WINDOW_STAMP_BUCKET_MS: i64 = 5_000;

fn hs_window_stamp(now: i64) -> i64 {
    now - now.rem_euclid(HS_WINDOW_STAMP_BUCKET_MS)
}

/// 起跟窗采样线程。
///
/// **不受 `memoryReaderEnabled` 门控**（D-19）：跟窗只用 Win32 窗口 API（`EnumWindows` /
/// `GetClientRect` / `GetForegroundWindow` / `IsIconic` …，见 [`hm_memory::window`]），pid 来自
/// 进程探测循环（[`hearthstone_pid`]：进程快照 + 窗口枚举），全程不打开炉石进程、不读内存。
/// 旧实现关掉内存读取就连跟窗 / 失焦隐藏一起停掉：Alt-Tab 到浏览器时悬浮层仍盖在上面（F2-07）。
///
/// 每拍经 [`crate::supervise::Supervisor::tick`] 隔离 panic（AR-05），panic 后退避并换一个
/// 全新的 [`hm_memory::WindowTracker`]。
pub fn spawn_window_tracker(app: &AppHandle) {
    use crate::supervise::{LoopId, Tick};
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut tracker = hm_memory::WindowTracker::new();
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(policy::HS_WINDOW_POLL_MS));
        // 休眠唤醒 / 退避后不补拍（C6）：默认 Burst 会一口气连采一串过期的窗口帧
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            let now = crate::logging::now_ms();
            let tick = ctx.supervisor().tick(LoopId::WindowTracker, now, || {
                window_tracker_tick(&handle, &mut tracker, now);
            });
            if let Tick::Panicked { backoff_ms } = tick {
                tracker = hm_memory::WindowTracker::new();
                tokio::time::sleep(std::time::Duration::from_millis(backoff_ms)).await;
            }
        }
    });
}

/// 跟窗采样的一拍。
fn window_tracker_tick(handle: &AppHandle, tracker: &mut hm_memory::WindowTracker, now: i64) {
    let Some(ctx) = handle.try_state::<AppContext>() else {
        return;
    };
    // D-19：跟窗与 `memoryReaderEnabled` 解耦——关掉内存读取只停内存读取线程，这里照常采样
    // UI-01：前台是自家悬浮层 / 面板时按「炉石在前台」算。先于跟窗帧更新——
    // 炉石失焦（被用户点中的独立面板抢走）的那一帧和这个结论要在同一次显隐刷新里生效
    let own_fg = policy::foreground_is_own_overlay(
        crate::windows::foreground_window_handle(),
        &ctx.own_overlay_hwnds(),
    );
    let own_fg_changed = ctx.with(|c| {
        let changed = c.own_overlay_foreground != own_fg;
        c.own_overlay_foreground = own_fg;
        changed
    });
    // pid 解析比跟窗贵得多（进程快照 + 模块扫描）：复用进程探测循环 2 s 一次的结果
    // （AR-07：探测独立于本开关；此前这里自己每 13 拍解析一次）
    let pid = match ctx.with(window_tracker_step) {
        TrackerStep::Poll(pid) => pid,
        // 炉石没在跑：与上面同理，清掉上一帧
        TrackerStep::Cleared { had } => {
            if had {
                tracker.reset();
                crate::overlay::update_overlay_visibility(handle);
                crate::app::broadcast(handle);
            }
            return;
        }
    };
    let ts = u64::try_from(now).unwrap_or(0);
    let Some(frame) = tracker.poll(pid, ts) else {
        // 没变化仍代表本拍成功确认了窗口；刷新新鲜度但不广播/重设几何。
        // 否则稳定窗口 15 秒后会被 overlay_target_bounds 误判为陈旧，
        // 从炉石客户区退回扣掉任务栏的 workArea。
        ctx.with(|c| refresh_hs_window_timestamp(&mut c.hs_window_vm, now));
        // 炉石那一侧没变，但前台在「自家悬浮层 ↔ 主窗 / 别的程序」之间切了：照样要刷显隐
        if own_fg_changed {
            crate::overlay::update_overlay_visibility(handle);
        }
        return;
    };
    // 窗口帧自带 GetDpiForWindow 结果；跨显示器时必须按炉石窗口自己的 DPI
    // 投影状态，不能沿用 overlay 尚未移动前所在显示器的 scale factor。
    let scale = hs_window_scale_factor(&frame, overlay_scale_factor(handle));
    let changed = ctx.with(|c| apply_window_frame(c, frame, scale, now));
    crate::overlay::update_overlay_visibility(handle);
    if changed {
        // 窗口真变了（移动 / 缩放 / 前后台 / 全屏切换）：推一帧（C1-12）
        crate::app::broadcast(handle);
    }
}

/// 跟窗一拍的门控（D-19）：只看进程探测循环给的 `hs_pid`，**不看 `memoryReaderEnabled`**——
/// 关掉内存读取只停内存读取线程，跟窗 / 失焦隐藏照常（F2-07）。跟窗要加任何门控都加在这里或
/// [`window_tracker_step`]，由 `window_tracking_is_decoupled_from_the_memory_reader_switch` 钉住。
pub(crate) fn window_tracking_pid(c: &crate::context::Ctx) -> Option<u32> {
    c.hs_pid
}

/// [`window_tracker_tick`] 在 `Ctx` 上的前半段：这拍要不要采样炉石窗口。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum TrackerStep {
    /// 炉石在跑：按这个 pid 采样窗口
    Poll(u32),
    /// 炉石没在跑：上一帧已清掉；`had` = 清之前有没有帧（有才要重设跟窗器、刷显隐、广播）
    Cleared { had: bool },
}

/// 跟窗一拍的判定与清帧（从 [`window_tracker_tick`] 抽出，不碰 `AppHandle`，可直接测）。
/// D-19 / F2-07：与 `memoryReaderEnabled` 无关——关掉内存读取仍采样、不清帧（R15b1-X1：
/// 行为由 `window_tracking_is_decoupled_from_the_memory_reader_switch` 驱动本函数钉住）。
pub(crate) fn window_tracker_step(c: &mut crate::context::Ctx) -> TrackerStep {
    match window_tracking_pid(c) {
        Some(pid) => TrackerStep::Poll(pid),
        None => TrackerStep::Cleared {
            had: clear_window_frame(c),
        },
    }
}

/// 一帧跟窗结果写进 `Ctx`；返回 `hs.hsWindow` 的内容是否变了（变了调用方 `broadcast()`，C1-12）。
///
/// 几何按内容指纹缓存（M2），`updatedAt` 按 [`HS_WINDOW_STAMP_BUCKET_MS`] 取整。
pub(crate) fn apply_window_frame(
    c: &mut crate::context::Ctx,
    frame: hm_memory::protocol::HsWindow,
    scale: f64,
    now: i64,
) -> bool {
    let key = policy::hs_window_fingerprint(Some(&frame));
    let changed = key != c.hs_window_key;
    if changed {
        c.hs_window_key = key;
        c.hs_window_vm = policy::hs_window_to_vm(
            Some(&frame),
            |r| hm_core::types::DipRect {
                x: r.x / scale,
                y: r.y / scale,
                width: r.width / scale,
                height: r.height / scale,
            },
            hs_window_stamp(now),
        );
    }
    c.hs_window = Some(frame);
    changed
}

/// 进程探测给不出 pid（炉石退出 / 快照单拍失败）：清掉上一帧；返回此前是否有帧（有则调用方
/// 重置跟踪器、刷显隐并广播）。
///
/// 指纹一并复位成「从没采过」的哨兵（IR-D-25，同 `Ctx` 的初值）：只清 VM 不清指纹的话，
/// pid 恢复后同一几何的帧被 [`apply_window_frame`] 判成「没变」，VM 一直是 None。
pub(crate) fn clear_window_frame(c: &mut crate::context::Ctx) -> bool {
    let had = c.hs_window.is_some();
    c.hs_window = None;
    c.hs_window_vm = None;
    c.hs_window_key = "\u{0}".to_string();
    had
}

/// 悬浮层所在显示器的缩放系数（物理 → 逻辑）。读不到按 1.0。
fn overlay_scale_factor(app: &AppHandle) -> f64 {
    crate::windows::overlay_window(app)
        .or_else(|| crate::windows::main_window(app))
        .and_then(|w| w.scale_factor().ok())
        .filter(|s| *s > 0.0)
        .unwrap_or(1.0)
}

fn hs_window_scale_factor(frame: &hm_memory::protocol::HsWindow, fallback: f64) -> f64 {
    frame
        .dpi
        .filter(|dpi| (48..=768).contains(dpi))
        .map(|dpi| f64::from(dpi) / 96.0)
        .or_else(|| (fallback.is_finite() && fallback > 0.0).then_some(fallback))
        .unwrap_or(1.0)
}

fn refresh_hs_window_timestamp(vm: &mut Option<hm_core::types::HsWindowVM>, now: i64) {
    if let Some(vm) = vm {
        vm.updated_at = hs_window_stamp(now);
    }
}

/// 炉石进程 pid（进程探测循环与跟窗共用）。
///
/// 走 [`hm_memory::proc::find_hearthstone_pid`]（D-19）：只做进程快照（按进程名）与顶层窗口枚举，
/// **不打开进程、不枚举模块、不读内存**，所以关掉内存读取后进程探测与跟窗仍在，也不再每 2 s
/// 以 `PROCESS_VM_READ` 打开一次游戏进程。旧实现走 `find_hearthstone`（附着判定：OpenProcess +
/// 模块枚举），只是为了拿 pid。闪屏期（mono 还没加载）同样给出 pid。
///
/// 直接是它的别名（A10：不再写一层函数体，拿 pid 就不可能改走附着判定）；非 Windows 上
/// hm-memory 的占位实现返回「找不到」而非 panic（规格 §2.4）。
pub use hm_memory::proc::find_hearthstone_pid as hearthstone_pid;

/* ─────────────────────── 内存读取线程 ─────────────────────── */

/// 竞技场选秀场景（`hm_memory::hs::SCENE_DRAFT`）。
const SCENE_DRAFT: i32 = 10;
/// 关掉时的空转节拍：线程常驻，用户在设置页来回扳开关不会反复起线程。
const DISABLED_IDLE_MS: u64 = 500;

/// 起内存读取线程（TS `MemoryReaderService.start()` 的进程内对位物）。
///
/// 线程内先 `App::new(embedded_table())`，之后按 [`ReaderCadence`] 到期 `capture()` 一帧。
/// 节奏按 v1：疑点 5 s / 热态 200 ms / 有关键数据 1 s / 否则 2 s 心跳
/// （[`hm_memory::sched::full_interval_ms`]，与侧车逐值一致，IR-D-03）；两次采样之间按
/// ≤500 ms 的切片睡眠，只为及时响应退出与开关。
///
/// **Linux**：`hm_memory::proc::find_hearthstone()` 恒 `NotRunning`，`capture()` 每帧
/// 返回 `{ok:true, attached:false}`，本线程因此只会往 `hs.memReader` 写一次
/// `{attached:false}` 然后静默（帧相同不触发广播）。
pub fn spawn_memory_reader(app: &AppHandle) {
    let handle = app.clone();
    let spawned = std::thread::Builder::new()
        .name("hm-memory".to_string())
        .spawn(move || memory_reader_loop(&handle));
    if let Err(e) = spawned {
        tracing::warn!("[memory] 内存读取线程起不来：{e}");
    }
}

fn memory_reader_loop(app: &AppHandle) {
    use crate::supervise::{LoopId, Tick};
    let table = hm_memory::offsets::embedded_table();
    let schema = table.schema.clone();
    let source = match &table.source {
        hm_memory::offsets::OffsetsSource::Embedded => "embedded".to_string(),
        hm_memory::offsets::OffsetsSource::File(p) => format!("file:{p}"),
    };
    let mut reader = hm_memory::runner::App::new(table);
    let mut cadence = ReaderCadence::new();
    let start = std::time::Instant::now();
    let mut was_enabled = true;
    loop {
        let Some(ctx) = app.try_state::<AppContext>() else {
            std::thread::sleep(std::time::Duration::from_millis(DISABLED_IDLE_MS));
            continue;
        };
        if ctx.with(|c| c.is_quitting) {
            return;
        }
        // 每拍隔离 panic（AR-05）：panic 后退避，并换一个全新的 reader（附着 / 类表缓存从头来）
        let tick = ctx
            .supervisor()
            .tick(LoopId::MemoryReader, crate::logging::now_ms(), || {
                memory_reader_tick(
                    app,
                    &mut reader,
                    &mut cadence,
                    &mut was_enabled,
                    start,
                    &schema,
                    &source,
                )
            });
        let wait = match tick {
            Tick::Ok(wait) => wait,
            Tick::Panicked { backoff_ms } => {
                reader = hm_memory::runner::App::new(hm_memory::offsets::embedded_table());
                cadence = ReaderCadence::new();
                crate::app::broadcast(app);
                backoff_ms
            }
        };
        std::thread::sleep(std::time::Duration::from_millis(wait));
    }
}

/// 一帧采样的排程输入（[`hm_memory::sched::full_interval_ms`] 的四个参数）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SampleFacts {
    pub attached: bool,
    pub has_critical: bool,
    pub hot: bool,
    pub suspect: bool,
}

impl SampleFacts {
    /// 从一帧算出；`suspect` 由调用方给。
    pub(crate) fn of(frame: &hm_memory::Frame, suspect: bool) -> Self {
        SampleFacts {
            attached: frame.attached,
            has_critical: frame.scene.is_some()
                || frame.rank.is_some()
                || frame.bg_rating.is_some()
                || frame.arena_draft.is_some(),
            hot: frame.scene == Some(SCENE_DRAFT)
                || frame.arena_draft.is_some()
                || frame.hover_card.is_some(),
            suspect,
        }
    }
}

/// 一帧 → `hs.memReader`（进程内读取线程用；换算见 [`crate::engine::frame_to_mem_reader`]）。
///
/// `offsetsSuspect` 取 reader 的锁存值（`hm_memory::runner::App::offsets_suspect`，IR-D-02）：
/// 帧上的 `diag = offsets-suspect` 是一次性诊断，只挂在起疑的那一帧上——TS 宿主锁存到关键字段恢复
/// 为止，进程内按当帧推导的话下一帧就把提示清掉，状态页 / 竞技场舞台只闪一下。未附着的帧不谈偏移失配。
pub(crate) fn mem_reader_vm(
    frame: &hm_memory::Frame,
    suspect_latched: bool,
    schema: &str,
    source: &str,
) -> hm_core::types::MemReaderVM {
    let mut vm = crate::engine::frame_to_mem_reader(frame, schema, source);
    if frame.ok && frame.attached && suspect_latched {
        vm.offsets_suspect = Some(true);
        // 疑点锁存期间读出的卡 id 同样不采信（IR-B-10）
        crate::engine::drop_untrusted_reads(&mut vm);
    }
    vm
}

/// 一帧 → 交给引擎的两份输入：`hs.memReader` 与投给 `ArenaStore` 的侧车牌集
/// （[`crate::engine::Engine::set_mem_reader`] 的两个参数）。
///
/// 偏移疑点期间（当帧 `diag` 或锁存，即 `vm.offsets_suspect == Some(true)`）牌集**不交**
/// （IR-B-10-r1）：[`mem_reader_vm`] 只清了 VM 里的候选 / 商店 / 悬停卡，而 `arena_draft.decks`
/// 会经 [`ArenaMemoryDeckApply::apply`] 整表替换进行中轮次的牌组并落盘、`underground_active`
/// 会回写轮次模式——偏移失准时读到的「像 id」的垃圾串写进 `ArenaStore` 比显示错候选更重。
/// 引擎那边 `set_mem_reader(.., None)` 不覆盖上一份尚未取走的可信牌集。
pub(crate) fn mem_reader_inputs(
    frame: &hm_memory::Frame,
    suspect_latched: bool,
    schema: &str,
    source: &str,
) -> (
    hm_core::types::MemReaderVM,
    Option<hm_memory::protocol::ArenaDraft>,
) {
    let vm = mem_reader_vm(frame, suspect_latched, schema, source);
    let arena_deck = if vm.offsets_suspect == Some(true) {
        None
    } else {
        frame.arena_draft.clone()
    };
    (vm, arena_deck)
}

/// 睡眠切片的下限（同侧车 `Scheduler::sleep_ms` 的 10 ms）：不空转。
const MIN_SLEEP_SLICE_MS: u64 = 10;

/// 内存读取线程的采样节拍（IR-D-03）。
///
/// 复用侧车 [`hm_memory::sched::Scheduler`] 的到期语义：采样周期与
/// [`hm_memory::sched::full_interval_ms`] 逐值一致（疑点 5 s / 热态 200 ms / 关键数据 1 s /
/// 心跳 2 s）。线程睡眠只是 ≤ [`DISABLED_IDLE_MS`] 的切片，用来及时响应退出与设置开关，
/// **不兼作采样周期**——旧实现把周期截到 ≤500 ms：未附着时每 500 ms 做一次进程快照并尝试附着，
/// 补丁日偏移失配时每 500 ms 整表扫类（侧车 5 s 一次），对局中可感知为卡顿。
pub(crate) struct ReaderCadence {
    sched: hm_memory::sched::Scheduler,
}

impl ReaderCadence {
    /// 新起的节拍：立刻采样。
    pub(crate) fn new() -> Self {
        ReaderCadence {
            sched: hm_memory::sched::Scheduler::new(0),
        }
    }

    /// `now`（线程启动以来的毫秒）这一拍该不该采样。跟窗由独立线程负责
    /// （[`spawn_window_tracker`]），这里只排完整帧。
    pub(crate) fn due(&self, now: u64) -> bool {
        self.sched.plan(now, false).full
    }

    /// 采样一帧之后排下一次采样（侧车 `Scheduler::note_full` 同一口径）。
    pub(crate) fn note_sample(&mut self, now: u64, facts: SampleFacts) {
        self.sched.note_full(
            now,
            facts.attached,
            facts.has_critical,
            facts.hot,
            facts.suspect,
        );
    }

    /// 距下一次采样该睡多久：切片 ≤ [`DISABLED_IDLE_MS`]，醒来没到期就再睡一片。
    pub(crate) fn sleep_ms(&self, now: u64) -> u64 {
        self.sched
            .full_wait_ms(now)
            .clamp(MIN_SLEEP_SLICE_MS, DISABLED_IDLE_MS)
    }
}

/// 内存读取的一拍；返回距下一拍该睡多久。
fn memory_reader_tick(
    app: &AppHandle,
    reader: &mut hm_memory::runner::App,
    cadence: &mut ReaderCadence,
    was_enabled: &mut bool,
    start: std::time::Instant,
    schema: &str,
    source: &str,
) -> u64 {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return DISABLED_IDLE_MS;
    };
    if !ctx.with(|c| c.settings.flag("memoryReaderEnabled")) {
        // 关掉时把上一帧整体丢弃（TS `setEnabled(false)` 里 `state = {attached:false}`）
        if *was_enabled {
            *was_enabled = false;
            // D-19：同时放掉附着（关闭对炉石进程的 VM_READ 句柄）——关掉就是真的不碰游戏进程了；
            // 重新打开时从头附着，并立刻采样
            *reader = hm_memory::runner::App::new(hm_memory::offsets::embedded_table());
            *cadence = ReaderCadence::new();
            // 只取引擎锁（S5）
            let changed = ctx
                .engine()
                .with(|e| e.set_mem_reader(None, None))
                .is_some();
            if changed {
                crate::app::broadcast(app);
            }
        }
        return DISABLED_IDLE_MS;
    }
    *was_enabled = true;

    let now = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    if !cadence.due(now) {
        return cadence.sleep_ms(now);
    }
    // 采样在锁外做（`ReadProcessMemory` 是阻塞系统调用，锁内不做 IO）
    let frame = reader.capture(now);
    // IR-D-02：疑点取锁存值——提示与 5 s 退避都要撑到关键数据恢复或脱离进程（侧车同口径）
    let suspect = reader.offsets_suspect();
    // IR-B-10-r1：疑点期的侧车牌集不交给引擎（不写 ArenaStore）
    let (vm, arena_deck) = mem_reader_inputs(&frame, suspect, schema, source);
    let facts = SampleFacts::of(&frame, suspect);

    // 只取引擎锁（S5：不在 `Ctx` 里等喂行）
    let changed = ctx
        .engine()
        .with(|e| {
            // 牌集由 `crate::app::drain_engine` 在锁外取走投给 `ArenaStore`
            e.set_mem_reader(Some(vm), arena_deck);
            e.take_changed()
        })
        .unwrap_or(false);
    if changed {
        crate::app::broadcast(app);
    }

    cadence.note_sample(now, facts);
    cadence.sleep_ms(now)
}

/* ─────────────────── 内存侧车的竞技场权威牌集 ─────────────────── */

/// TS `pickArenaMemoryDeck`：按 Firestone `ReadArenaDeck` 规则挑当前权威 slots。
///
/// 模式已知时**禁止跨普通 / 地下回退**（宁可不写，也不能用错模式的牌集覆盖 `ArenaStore`，
/// A-06）；只有模式未知时才保留启发式回退。`redraft` 只在地下模式有意义。
#[must_use]
pub fn pick_arena_memory_deck(
    decks: &hm_memory::protocol::ArenaDecks,
    underground_active: Option<bool>,
    redrafting: bool,
    mode: Option<hm_core::types::ArenaMode>,
) -> Option<&hm_memory::protocol::DeckSlots> {
    use hm_core::types::ArenaMode;
    let known_normal = mode == Some(ArenaMode::Normal);
    let known_underground = mode == Some(ArenaMode::Underground)
        || (mode.is_none() && underground_active == Some(true));

    if known_normal {
        return decks.draft.as_ref();
    }
    if known_underground {
        if redrafting {
            if let Some(d) = decks.underground_redraft.as_ref() {
                return Some(d);
            }
        }
        return decks
            .underground_draft
            .as_ref()
            .or(decks.underground_redraft.as_ref());
    }
    if redrafting {
        if let Some(d) = decks.underground_redraft.as_ref() {
            return Some(d);
        }
    }
    // 模式未知且只有地下牌集：按地下走
    if mode.is_none() && decks.underground_draft.is_some() && decks.draft.is_none() {
        return decks
            .underground_draft
            .as_ref()
            .or(decks.underground_redraft.as_ref());
    }
    decks
        .draft
        .as_ref()
        .or(decks.underground_draft.as_ref())
        .or(decks.underground_redraft.as_ref())
}

/// TS `arenaDeckFingerprint`：`cardIdxcount|…`。
#[must_use]
fn arena_deck_fingerprint(slots: &[hm_memory::protocol::DeckSlot]) -> String {
    slots
        .iter()
        .map(|s| format!("{}x{}", s.card_id, s.count))
        .collect::<Vec<_>>()
        .join("|")
}

/// 轮次已存牌集的指纹，与 [`arena_deck_fingerprint`] 同口径（TS `arenaDeckFingerprint(run.deck)`）。
#[must_use]
fn run_deck_fingerprint(deck: &[hm_core::types::ArenaDeckEntry]) -> String {
    deck.iter()
        .map(|d| format!("{}x{}", d.card_id, d.count))
        .collect::<Vec<_>>()
        .join("|")
}

/// 侧车牌表归一到**并入前的主牌区**（IR2-I-08）：`m_draftDeck` 带不带贝阿特丽克丝组卡并入的复制还待真机
/// 确认（⏳），按轮次备牌区里的并入类条目剥掉（[`hm_data::arena::strip_merged_sideboard_copies`]），与
/// `ArenaRun.deck` 同口径比指纹、写入——两种口径的同一副牌不会被当成「牌集变了」来回改写。
fn arena_memory_main_slots(
    slots: &[hm_memory::protocol::DeckSlot],
    sideboards: &[hm_core::types::ArenaSideboardEntry],
) -> Vec<hm_memory::protocol::DeckSlot> {
    if !sideboards.iter().any(|e| e.merge_copies.is_some()) {
        return slots.to_vec();
    }
    let rows: Vec<hm_core::types::ArenaDeckEntry> = slots
        .iter()
        .map(|s| hm_core::types::ArenaDeckEntry {
            card_id: s.card_id.clone(),
            count: i64::from(s.count),
        })
        .collect();
    hm_data::arena::strip_merged_sideboard_copies(&rows, sideboards)
        .into_iter()
        .map(|e| hm_memory::protocol::DeckSlot {
            // 只减不增：不会超出原来的 i32
            count: i32::try_from(e.count).unwrap_or(i32::MAX),
            card_id: e.card_id,
        })
        .collect()
}

/// `DeckSlots` → `apply_authoritative_card_ids` 要的逐张 id 列表。
#[must_use]
fn expand_slots(slots: &[hm_memory::protocol::DeckSlot]) -> Vec<String> {
    let mut out = Vec::new();
    for s in slots {
        for _ in 0..s.count.max(0) {
            out.push(s.card_id.clone());
        }
    }
    out
}

/// 帧计数表（`HsVM.memoryReader.arenaDeckFrameStats`）：键 → 帧数与首末时刻。
pub type ArenaDeckFrameStats = IndexMap<String, hm_core::types::ArenaDeckFrameStat>;

/// 汇总日志节流（TS `ARENA_DECK_FRAME_LOG_MS`）：每 60 s 或键集合变化时打一条。
pub const ARENA_DECK_FRAME_LOG_MS: i64 = 60_000;

/// TS `applyMemoryArenaDeck` 的去重状态与 A-01 影响度量（TS 的 `ctx.arenaMemoryDeckApply`
/// + `arenaDeckFrameStats*` 三个字段）。
#[derive(Debug, Default)]
pub struct ArenaMemoryDeckApply {
    last_run_id: String,
    last_fp: String,
    /// 帧计数（Q6 的裁决依据，CR-28）：进程内累计。
    stats: ArenaDeckFrameStats,
    /// 上次打汇总日志 / 发布快照的时刻与当时的键数。
    log_at: i64,
    log_keys: usize,
    /// 低频快照（随 `hs.memReader.arenaDeckFrameStats` 下发）；`None` = 还没发布过。
    published: Option<ArenaDeckFrameStats>,
}

impl ArenaMemoryDeckApply {
    /// 投一帧。返回是否有变化（调用方据此抬版本号 / 广播）。
    ///
    /// 门禁与 TS 一致：无进行中轮次 / 空快照**只读不写、绝不建轮**（A-01）；
    /// 侧车的 `m_undergroundActive` 只补写模式未知的进行中轮次，不覆盖手选与对局 gameType。
    ///
    /// `scene` 是同一拍 `hs.memReader.scene`（帧计数的第三维），`now` 是 epoch ms。
    pub fn apply(
        &mut self,
        stores: &crate::stores::Stores,
        draft: &hm_memory::protocol::ArenaDraft,
        scene: Option<i64>,
        now: i64,
    ) -> bool {
        use hm_core::types::ArenaMode;
        let (run_id, run_mode, redrafting, run_deck_fp, run_sideboards) = stores.with_arena(|a| {
            a.current()
                .map_or((None, None, false, String::new(), Vec::new()), |r| {
                    (
                        Some(r.id.clone()),
                        r.mode,
                        r.redrafting == Some(true),
                        run_deck_fingerprint(r.deck.as_deref().unwrap_or_default()),
                        r.sideboards.clone().unwrap_or_default(),
                    )
                })
        });
        let mut changed = false;
        // 模式回写（run.mode 未知时才写）
        if run_id.is_some() && run_mode.is_none() {
            if let Some(ug) = draft.underground_active {
                let next = if ug {
                    ArenaMode::Underground
                } else {
                    ArenaMode::Normal
                };
                if stores.with_arena(|a| a.set_current_mode(next, None)) {
                    stores.bump_arena_revision();
                    changed = true;
                }
            }
        }
        let Some(decks) = draft.decks.as_ref() else {
            return changed;
        };
        let picked = pick_arena_memory_deck(decks, draft.underground_active, redrafting, run_mode);
        // A-01 影响度量（CR-28）：门禁之前计数，挡下的帧也要记（Q6 要看的正是这部分）
        changed |= self.note_frame(&arena_deck_frame_key(run_id.is_some(), picked, scene), now);
        let Some(slots) = picked.filter(|d| !d.slots.is_empty()) else {
            return changed;
        };
        // 无进行中轮次：只读不写（建幽灵轮会截胡后续 add_pick）
        let Some(run_id) = run_id else { return changed };
        // 指纹按 run 复位：换轮后相同 slots 仍要写一次
        if self.last_run_id != run_id {
            self.last_run_id.clone_from(&run_id);
            self.last_fp.clear();
        }
        // IR2-I-08：按并入前的主牌区比指纹 / 写入（侧车含不含并入的复制都读成同一副）
        let main_slots = arena_memory_main_slots(&slots.slots, &run_sideboards);
        let fp = arena_deck_fingerprint(&main_slots);
        // 跳过条件与 TS 同（CR-27）：与上次写入相同**且**轮次当前牌集也相同。
        // 只比 last_fp 的话，牌集被开局码 / 日志快照改写后同一侧车帧永远不会再纠正
        if fp == self.last_fp && run_deck_fp == fp {
            return changed;
        }
        // 只在真的写入后记指纹：没写成（内容相同 / 门禁挡下）的下一帧还要再试
        if stores.apply_memory_arena_deck(&expand_slots(&main_slots), Some(&run_id)) {
            self.last_fp = fp;
            changed = true;
        }
        changed
    }
}

impl ArenaMemoryDeckApply {
    /// 记一帧并按节流发布快照、打汇总日志（TS `noteArenaDeckFrame` + `publishArenaDeckFrameStats`）。
    /// 返回快照是否刚更新（调用方据此广播，让状态页拿到新数字）。
    fn note_frame(&mut self, key: &str, now: i64) -> bool {
        match self.stats.get_mut(key) {
            Some(cur) => {
                cur.frames += 1;
                cur.last_ts = now;
            }
            None => {
                self.stats.insert(
                    key.to_string(),
                    hm_core::types::ArenaDeckFrameStat {
                        frames: 1,
                        first_ts: now,
                        last_ts: now,
                    },
                );
            }
        }
        let keys = self.stats.len();
        if !arena_deck_frame_stats_should_log(now, self.log_at, keys, self.log_keys) {
            return false;
        }
        self.log_at = now;
        self.log_keys = keys;
        self.published = Some(self.stats.clone());
        tracing::info!(
            "[arena] sidecar deck frames: {}",
            format_arena_deck_frame_stats(&self.stats)
        );
        true
    }

    /// 最近一次发布的帧计数快照（TS `ctx.arenaDeckFrameStatsPublished`）。
    #[must_use]
    pub fn published(&self) -> Option<&ArenaDeckFrameStats> {
        self.published.as_ref()
    }
}

/// 汇总日志 / 状态页一行（TS `formatArenaDeckFrameStats`）：按帧数降序（同数保持出现顺序），
/// `键×帧数` 以 ` · ` 相连。
#[must_use]
pub fn format_arena_deck_frame_stats(stats: &ArenaDeckFrameStats) -> String {
    let mut rows: Vec<(&String, i64)> = stats.iter().map(|(k, v)| (k, v.frames)).collect();
    // 稳定排序：同帧数保持出现顺序（JS `Array.prototype.sort` 同样稳定）
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    rows.iter()
        .map(|(k, n)| format!("{k}×{n}"))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// 汇总日志节流（TS `arenaDeckFrameStatsShouldLog`）。
#[must_use]
pub fn arena_deck_frame_stats_should_log(
    now: i64,
    last_log_at: i64,
    key_count: usize,
    last_key_count: usize,
) -> bool {
    key_count != last_key_count || now - last_log_at >= ARENA_DECK_FRAME_LOG_MS
}

/// 帧计数的键（TS `arenaDeckFrameStatKey`）：`<run|noRun>/<none|empty|nonEmpty>/scene<n|?>`。
#[must_use]
fn arena_deck_frame_key(
    has_run: bool,
    slots: Option<&hm_memory::protocol::DeckSlots>,
    scene: Option<i64>,
) -> String {
    let slots = match slots {
        None => "none",
        Some(d) if d.slots.is_empty() => "empty",
        Some(_) => "nonEmpty",
    };
    let scene = scene.map_or_else(|| "?".to_string(), |n| n.to_string());
    format!(
        "{}/{slots}/scene{scene}",
        if has_run { "run" } else { "noRun" }
    )
}

/// [`crate::app::drain_engine`] 的入口：把内存侧车读到的牌集投给 `ArenaStore`。
///
/// 去重状态（TS 里挂在 `AppContext` 上的 `arenaMemoryDeckApply`）与帧计数的已发布快照住在
/// [`crate::stores::Stores`] 里（C1-10）：原先是两个进程级 `static`，同进程的多份存储
/// （并行单测）共用一份去重指纹与计数，互相串味；状态帧还要在 `Ctx` 锁内再取一把全局锁。
/// 快照的读者见 [`crate::stores::Stores::arena_deck_frame_stats`]。
pub fn apply_memory_arena_deck(
    stores: &crate::stores::Stores,
    draft: &hm_memory::protocol::ArenaDraft,
    scene: Option<i64>,
    now: i64,
) -> bool {
    stores.with_arena_mem_deck(|state| state.apply(stores, draft, scene, now))
}

/// `memoryReaderEnabled` 改动时的钩子（TS `syncMemoryReader`）。
///
/// 内存读取线程自己每拍读设置，所以这里只需要立刻刷新一次悬浮层，不必等下一拍。
/// 跟窗 / 失焦隐藏不随这个开关变（D-19，见 [`spawn_window_tracker`]）。
pub fn sync_memory_reader(app: &AppHandle) {
    crate::overlay::update_overlay_visibility(app);
}

#[cfg(test)]
mod tests {
    /// D-19：跟窗一拍的门控只看进程探测给的 pid，与 `memoryReaderEnabled` 解耦——关掉内存读取
    /// 仍能跟窗 / 失焦隐藏（F2-07）；pid 来源 `hearthstone_pid` 就是 hm-memory 不打开进程的
    /// `find_hearthstone_pid` 的别名（`pub use`，没有函数体可漂移；该函数体由 hm-memory
    /// `pid_lookup_never_opens_the_process` 守着）。R15b1-X1：驱动 `window_tracker_tick` 的前半段
    /// [`super::window_tracker_step`]（tick 本体要 `AppHandle`），断言关掉内存读取时仍采样、上一帧不被清。
    #[test]
    fn window_tracking_is_decoupled_from_the_memory_reader_switch() {
        let dir = tempfile::tempdir().expect("临时目录");
        let app = crate::context::test_context(dir.path());
        let mut off = serde_json::Map::new();
        off.insert(
            "memoryReaderEnabled".to_string(),
            serde_json::Value::Bool(false),
        );
        app.with(|c| c.settings.set(&off)).expect("关掉内存读取");
        assert!(!app.with(|c| c.settings.flag("memoryReaderEnabled")));
        // 上一帧还在（跟着窗）：关掉内存读取后的这一拍仍要采样，不能清帧
        app.with(|c| {
            c.hs_pid = Some(4242);
            c.hs_window = Some(hm_memory::protocol::HsWindow {
                present: true,
                pid: Some(4242),
                ..Default::default()
            });
            c.hs_window_vm = Some(hm_core::types::HsWindowVM::default());
        });
        assert_eq!(
            app.with(super::window_tracker_step),
            super::TrackerStep::Poll(4242),
            "关掉内存读取仍跟窗"
        );
        assert!(
            app.with(|c| c.hs_window.is_some() && c.hs_window_vm.is_some()),
            "仍跟窗时不清上一帧"
        );
        // 炉石退出才停：清帧（有过帧，调用方据此重设跟窗器、刷显隐、广播）
        app.with(|c| c.hs_pid = None);
        assert_eq!(
            app.with(super::window_tracker_step),
            super::TrackerStep::Cleared { had: true },
            "炉石没在跑才停"
        );
        assert!(app.with(|c| c.hs_window.is_none() && c.hs_window_vm.is_none()));
        assert_eq!(
            app.with(super::window_tracker_step),
            super::TrackerStep::Cleared { had: false },
            "没帧可清就不再触发重设 / 广播"
        );
    }

    /// IR-D-03：进程内采样周期与侧车逐值一致（`sched::full_interval_ms`：疑点 5 s / 热态 200 ms /
    /// 关键数据 1 s / 心跳 2 s），线程睡眠只是 ≤500 ms 的切片（及时响应退出与开关）。旧实现把周期
    /// 截到 ≤500 ms：未附着时每 500 ms 做一次进程快照并尝试附着，补丁日偏移失配时每 500 ms 整表扫类
    /// （侧车 5 s 一次）。REVIEW §4.1 第 9 条从「待真机」改成代码门禁。
    #[test]
    fn reader_cadence_matches_the_sidecar_intervals() {
        use super::{ReaderCadence, SampleFacts, DISABLED_IDLE_MS};
        let facts = |attached, has_critical, hot, suspect| SampleFacts {
            attached,
            has_critical,
            hot,
            suspect,
        };
        let cases = [
            // 未附着：2 s 心跳（不是 500 ms）
            (facts(false, false, false, false), 2_000),
            (facts(true, false, false, false), 2_000),
            (facts(true, true, false, false), 1_000),
            (facts(true, true, true, false), 200),
            // 疑点（偏移失配）：5 s 退避
            (facts(true, false, false, true), 5_000),
        ];
        const T0: u64 = 10_000;
        for (f, period) in cases {
            assert_eq!(
                hm_memory::sched::full_interval_ms(f.attached, f.has_critical, f.hot, f.suspect),
                period,
                "侧车口径"
            );
            let mut c = ReaderCadence::new();
            assert!(c.due(T0), "新起的节拍立刻采样");
            c.note_sample(T0, f);
            assert!(!c.due(T0 + period - 1), "{f:?}：周期内不再采样");
            assert!(c.due(T0 + period), "{f:?}：到期采样");
            // 睡眠按 ≤500 ms 的切片推进，睡到到期点为止
            let mut now = T0;
            while !c.due(now) {
                let slice = c.sleep_ms(now);
                assert!(
                    (1..=DISABLED_IDLE_MS).contains(&slice),
                    "{f:?}：切片 {slice}"
                );
                now += slice;
            }
            assert!(now < T0 + period + DISABLED_IDLE_MS, "{f:?}：不睡过头");
        }
    }

    /// IR-D-02（F2-10）：偏移失配提示从首次成立起保持（侧车 `DiagState` 的锁存值），直到读到关键数据
    /// 或脱离进程才清。旧实现按当帧 `diag` 推导：一次性诊断只挂在第 10 次空读那一帧上，下一帧
    /// 就把提示清掉——状态页 / 竞技场舞台只闪 ≤500 ms，又回到「什么都没有」。
    #[test]
    fn offsets_suspect_stays_latched_until_critical_data_or_detach() {
        use hm_memory::protocol::DIAG_OFFSETS_SUSPECT;
        use hm_memory::sched::{DiagState, CRITICAL_NULL_THRESHOLD};
        // 与 `runner::App::capture` 同形：关键读取全空时计数，诊断只挂在起疑的那一帧上
        let sample = |diag: &mut DiagState, frame: hm_memory::Frame, has_critical: bool| {
            let mut frame = frame;
            if diag.note(has_critical) {
                frame.diag = Some(DIAG_OFFSETS_SUSPECT);
            }
            super::mem_reader_vm(&frame, diag.suspect(), "schema", "embedded").offsets_suspect
        };
        let threshold = usize::try_from(CRITICAL_NULL_THRESHOLD).expect("阈值为正");
        let mut diag = DiagState::default();
        let seen: Vec<Option<bool>> = (0..threshold + 5)
            .map(|_| sample(&mut diag, hm_memory::Frame::attached(1), false))
            .collect();
        assert!(
            seen[..threshold - 1].iter().all(Option::is_none),
            "未满阈值不报：{seen:?}"
        );
        assert!(
            seen[threshold - 1..].iter().all(|s| *s == Some(true)),
            "起疑后空帧 ×N 仍锁存：{seen:?}"
        );
        // 读到场景（关键数据）：清
        let mut with_scene = hm_memory::Frame::attached(1);
        with_scene.scene = Some(2);
        assert_eq!(sample(&mut diag, with_scene, true), None);
        // 再次起疑后脱离进程：清（`capture` 在 ProcessOnly / NotRunning / Denied 分支复位诊断）
        for _ in 0..threshold {
            let _ = sample(&mut diag, hm_memory::Frame::attached(1), false);
        }
        assert!(diag.suspect(), "夹具：再次起疑");
        diag.reset();
        let detached = hm_memory::Frame::detached(Some(1));
        assert_eq!(
            super::mem_reader_vm(&detached, diag.suspect(), "s", "e").offsets_suspect,
            None
        );
        // 未附着的帧不谈偏移失配（锁存值即便还没复位）
        assert_eq!(
            super::mem_reader_vm(&detached, true, "s", "e").offsets_suspect,
            None
        );
    }

    use super::{
        apply_window_frame, arena_deck_fingerprint, expand_slots, hs_window_scale_factor,
        pick_arena_memory_deck, refresh_hs_window_timestamp,
    };
    use crate::policy::{hs_window_fingerprint, hs_window_to_vm};
    use hm_core::types::ArenaMode;
    use hm_memory::protocol::{ArenaDecks, DeckSlot, DeckSlots, HsWindow, Rect};

    fn slots(tag: &str) -> DeckSlots {
        DeckSlots {
            slots: vec![DeckSlot {
                card_id: tag.to_string(),
                count: 2,
            }],
        }
    }

    /// IR-B-10：偏移失配提示锁存期间（后续帧不再带 `diag`）读出的候选 / 商店 / 悬停卡同样不采信。
    #[test]
    fn latched_offsets_suspect_drops_untrusted_reads() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        let frame = hm_memory::Frame {
            attached: true,
            arena_draft: Some(hm_memory::protocol::ArenaDraft {
                choices: Some(s(&["Default", "m_actor", "CS2_029"])),
                ..Default::default()
            }),
            bg_shop: Some(s(&["Default", "m_minions"])),
            hover_card: Some("m_cardId".to_string()),
            ..hm_memory::Frame::default()
        };
        let vm = super::mem_reader_vm(&frame, true, "schema", "embedded");
        assert_eq!(vm.offsets_suspect, Some(true));
        assert!(vm.bg_shop.is_none());
        assert!(vm.arena_choices.is_none());
        assert!(vm.hover_card_id.is_none());
        // 锁存放掉之后照常采信
        let vm = super::mem_reader_vm(&frame, false, "schema", "embedded");
        assert_eq!(vm.bg_shop.map(|v| v.len()), Some(2));
    }

    /// IR-B-10-r1：偏移疑点期间（当帧 `diag` 或锁存）侧车牌集不交给引擎——进行中轮次的牌组与模式
    /// 都不被改写（`decks` 会整表替换牌组并落盘，`underground_active` 会回写模式）；疑点放掉后
    /// 可信读取照常写入。走生产那一串：`mem_reader_inputs` → `Engine::set_mem_reader` →
    /// `Engine::drain` → `app::deliver_drain` → `ArenaStore`。
    #[test]
    fn offsets_suspect_arena_deck_never_reaches_the_arena_store() {
        use hm_memory::protocol::{ArenaDraft, DIAG_OFFSETS_SUSPECT};
        fn run_mode(s: &crate::stores::Stores) -> Option<ArenaMode> {
            s.with_arena(|a| a.current().and_then(|r| r.mode))
        }
        let frame = |deck: DeckSlots, underground: bool| hm_memory::Frame {
            attached: true,
            arena_draft: Some(ArenaDraft {
                underground_active: Some(underground),
                decks: Some(ArenaDecks {
                    draft: Some(deck.clone()),
                    underground_draft: Some(deck),
                    ..ArenaDecks::default()
                }),
                ..ArenaDraft::default()
            }),
            ..hm_memory::Frame::default()
        };
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = crate::stores::test_stores(dir.path());
        let s: &crate::stores::Stores = &stores;
        let now = hm_data::clock::system_now_ms();
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now), false);
        });
        assert_eq!(run_mode(s), None, "前提：模式未知的进行中轮次");
        let mut engine = crate::test_support::test_engine();

        // 偏移失准时读到的「像 id」的字段名；①当帧 diag 起疑 ②锁存（后续帧不再带 diag）
        let garbage = frame(slots("m_actor"), true);
        let mut diag_frame = garbage.clone();
        diag_frame.diag = Some(DIAG_OFFSETS_SUSPECT);
        for (f, latched) in [(&diag_frame, false), (&garbage, true)] {
            let (vm, deck) = super::mem_reader_inputs(f, latched, "schema", "embedded");
            assert_eq!(vm.offsets_suspect, Some(true), "夹具：疑点成立");
            assert!(deck.is_none(), "疑点期的侧车牌集不交给引擎");
            engine.set_mem_reader(Some(vm), deck);
            let drain = engine.drain();
            assert!(drain.memory_deck.is_none());
            let _ = crate::app::deliver_drain(s, &drain);
        }
        assert!(
            run_state(s).1.is_empty(),
            "疑点期 ArenaStore 的牌组不被写入"
        );
        assert_eq!(run_mode(s), None, "疑点期不回写轮次模式");

        // 疑点放掉：可信读取照常写入（模式回写 + 牌组）
        let trusted = frame(slots("CS2_029"), false);
        let (vm, deck) = super::mem_reader_inputs(&trusted, false, "schema", "embedded");
        assert_eq!(vm.offsets_suspect, None);
        assert!(deck.is_some());
        engine.set_mem_reader(Some(vm), deck);
        assert!(crate::app::deliver_drain(s, &engine.drain()));
        assert_eq!(run_state(s).1, vec!["CS2_029x2".to_string()]);
        assert_eq!(run_mode(s), Some(ArenaMode::Normal));
    }

    fn first(d: Option<&DeckSlots>) -> Option<&str> {
        d.map(|d| d.slots[0].card_id.as_str())
    }

    #[test]
    fn window_state_uses_hearthstone_dpi_before_overlay_fallback() {
        let mut frame = HsWindow {
            dpi: Some(120),
            ..HsWindow::default()
        };
        assert_eq!(hs_window_scale_factor(&frame, 1.0), 1.25);
        frame.dpi = Some(144);
        assert_eq!(hs_window_scale_factor(&frame, 1.0), 1.5);
        frame.dpi = None;
        assert_eq!(hs_window_scale_factor(&frame, 1.25), 1.25);
        assert_eq!(hs_window_scale_factor(&frame, 0.0), 1.0);
    }

    /// C1-12：窗口没变时每拍刷新 `updatedAt`（150 ms）会让热帧指纹每拍都变，广播去重在生产里
    /// 整个失效；按 5 s 取整后同一窗口内的连续采样指纹不变，而 15 s 的新鲜度判定仍然成立。
    #[test]
    fn unchanged_window_poll_stamp_is_bucketed() {
        let mut vm = Some(hm_core::types::HsWindowVM {
            updated_at: 0,
            ..hm_core::types::HsWindowVM::default()
        });
        refresh_hs_window_timestamp(&mut vm, 20_150);
        let a = vm.as_ref().map(|v| v.updated_at);
        refresh_hs_window_timestamp(&mut vm, 20_300);
        let b = vm.as_ref().map(|v| v.updated_at);
        assert_eq!(a, b, "同一 5 s 桶里连续两拍，updatedAt 不得变化");
        assert_eq!(a, Some(20_000));
        refresh_hs_window_timestamp(&mut vm, 25_010);
        assert_eq!(vm.as_ref().map(|v| v.updated_at), Some(25_000));
        // 新鲜度（15 s）在取整后照样成立
        assert!(crate::policy::hs_window_fresh(
            vm.as_ref(),
            25_010 + 9_000,
            crate::policy::HS_WINDOW_STALE_MS
        ));
    }

    /// C1-12：跟窗一拍里窗口指纹变了要让调用方广播（状态页「请改无边框窗口」、对手手牌
    /// 标记层「未跟窗」不再停在旧值）；指纹没变不广播。
    #[test]
    fn window_fingerprint_change_asks_for_a_broadcast() {
        let dir = tempfile::tempdir().expect("临时目录");
        let app = crate::context::test_context(dir.path());
        let frame = HsWindow {
            present: true,
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 1600,
                h: 900,
            }),
            ts: 1,
            ..HsWindow::default()
        };
        assert!(app.with(|c| apply_window_frame(c, frame.clone(), 1.0, 10_000)));
        let same = HsWindow {
            ts: 2,
            ..frame.clone()
        };
        assert!(
            !app.with(|c| apply_window_frame(c, same, 1.0, 10_150)),
            "只有 ts 变了：指纹不变，不广播"
        );
        let bigger = HsWindow {
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
            }),
            ts: 3,
            ..frame
        };
        assert!(app.with(|c| apply_window_frame(c, bigger, 1.0, 10_300)));
        let vm = app.with(|c| c.hs_window_vm.clone()).expect("有 VM");
        assert_eq!(vm.updated_at, 10_000, "updatedAt 也按 5 s 取整");
        assert!((vm.client.width - 1920.0).abs() < f64::EPSILON);
    }

    /// IR-D-25：pid 被置 None 的那一拍（跟窗尚未采到 absent 的竞态，或进程快照单拍失败）清掉了
    /// VM，却留着旧指纹；下一拍 pid 恢复、同一几何的帧再到时 `apply_window_frame` 判「没变」，
    /// `hs_window_vm` 一直是 None——悬浮层回落显示器工作区、状态页「未跟随」，直到窗口任一字段变化。
    #[test]
    fn window_vm_is_rebuilt_after_a_pid_gap_with_the_same_geometry() {
        let dir = tempfile::tempdir().expect("临时目录");
        let app = crate::context::test_context(dir.path());
        let frame = HsWindow {
            present: true,
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 1600,
                h: 900,
            }),
            ts: 1,
            ..HsWindow::default()
        };
        assert!(app.with(|c| apply_window_frame(c, frame.clone(), 1.0, 10_000)));
        assert!(app.with(|c| c.hs_window_vm.is_some()), "夹具：首帧建出 VM");
        // pid 空缺的那一拍
        assert!(app.with(super::clear_window_frame), "此前有帧");
        assert!(app.with(|c| c.hs_window.is_none() && c.hs_window_vm.is_none()));
        // pid 恢复，窗口没动：同一几何的帧再到
        let again = HsWindow { ts: 2, ..frame };
        let changed = app.with(|c| apply_window_frame(c, again, 1.0, 10_300));
        assert!(
            app.with(|c| c.hs_window_vm.is_some()),
            "同一几何也要重建 VM，否则悬浮层停在回落位置"
        );
        assert!(changed, "VM 从无到有要广播");
    }

    #[test]
    fn unchanged_window_poll_keeps_cached_vm_fresh() {
        let mut vm = Some(hm_core::types::HsWindowVM {
            updated_at: 10,
            ..hm_core::types::HsWindowVM::default()
        });
        refresh_hs_window_timestamp(&mut vm, 20_000);
        assert_eq!(vm.expect("cached window").updated_at, 20_000);

        let mut absent = None;
        refresh_hs_window_timestamp(&mut absent, 20_000);
        assert!(absent.is_none());
    }

    /// A-06：模式已知时禁止跨普通 / 地下回退——宁可不写，也不能写错模式的牌集。
    #[test]
    fn known_mode_never_falls_back_across_modes() {
        let only_ug = ArenaDecks {
            underground_draft: Some(slots("ug")),
            ..ArenaDecks::default()
        };
        // 已知普通场：只认 draft，没有就不写
        assert_eq!(
            first(pick_arena_memory_deck(
                &only_ug,
                Some(true),
                false,
                Some(ArenaMode::Normal)
            )),
            None,
            "普通 run 不得吃 undergroundDraft"
        );
        let only_normal = ArenaDecks {
            draft: Some(slots("n")),
            ..ArenaDecks::default()
        };
        assert_eq!(
            first(pick_arena_memory_deck(
                &only_normal,
                None,
                false,
                Some(ArenaMode::Underground)
            )),
            None,
            "地下 run 不得吃 draft"
        );
    }

    /// 重抽只在地下模式有意义，且优先于 undergroundDraft。
    #[test]
    fn redraft_wins_in_underground_only() {
        let decks = ArenaDecks {
            draft: Some(slots("n")),
            underground_draft: Some(slots("ug")),
            underground_redraft: Some(slots("re")),
        };
        assert_eq!(
            first(pick_arena_memory_deck(
                &decks,
                None,
                true,
                Some(ArenaMode::Underground)
            )),
            Some("re")
        );
        assert_eq!(
            first(pick_arena_memory_deck(
                &decks,
                None,
                false,
                Some(ArenaMode::Underground)
            )),
            Some("ug")
        );
        // 普通场即便 redrafting 也只认 draft
        assert_eq!(
            first(pick_arena_memory_deck(
                &decks,
                None,
                true,
                Some(ArenaMode::Normal)
            )),
            Some("n")
        );
    }

    /// 模式未知：侧车旗标参与判断，否则按「只有地下牌集就走地下」的启发式。
    #[test]
    fn unknown_mode_keeps_the_heuristics() {
        let both = ArenaDecks {
            draft: Some(slots("n")),
            underground_draft: Some(slots("ug")),
            underground_redraft: None,
        };
        assert_eq!(
            first(pick_arena_memory_deck(&both, Some(true), false, None)),
            Some("ug"),
            "旗标说地下就按地下"
        );
        assert_eq!(
            first(pick_arena_memory_deck(&both, None, false, None)),
            Some("n"),
            "两份都在且无旗标：按普通"
        );
        let only_ug = ArenaDecks {
            underground_draft: Some(slots("ug")),
            ..ArenaDecks::default()
        };
        assert_eq!(
            first(pick_arena_memory_deck(&only_ug, None, false, None)),
            Some("ug"),
            "只有地下牌集：按地下"
        );
        assert!(pick_arena_memory_deck(&ArenaDecks::default(), None, false, None).is_none());
    }

    /// 指纹按 `cardIdxcount` 拼；展开按份数逐张。
    #[test]
    fn fingerprint_and_expansion_match_ts() {
        let s = vec![
            DeckSlot {
                card_id: "A".into(),
                count: 2,
            },
            DeckSlot {
                card_id: "B".into(),
                count: 1,
            },
        ];
        assert_eq!(arena_deck_fingerprint(&s), "Ax2|Bx1");
        assert_eq!(expand_slots(&s), vec!["A", "A", "B"]);
        assert_eq!(arena_deck_fingerprint(&[]), "");
        // 负数份数不展开成无限循环
        assert!(expand_slots(&[DeckSlot {
            card_id: "A".into(),
            count: -3
        }])
        .is_empty());
    }

    /// 跟窗线程的去重口径：指纹相同就不重算 VM（`updatedAt` 不推进）。
    #[test]
    fn identical_frames_keep_updated_at() {
        let frame = HsWindow {
            present: true,
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 1600,
                h: 900,
            }),
            ts: 1,
            ..HsWindow::default()
        };
        let key1 = hs_window_fingerprint(Some(&frame));
        let vm1 = hs_window_to_vm(Some(&frame), |r| r, 1000).expect("有 VM");
        let mut later = frame.clone();
        later.ts = 9999;
        assert_eq!(hs_window_fingerprint(Some(&later)), key1, "ts 变不算变");
        // 指纹相同 → 线程不会重算，updatedAt 停在 1000
        assert_eq!(vm1.updated_at, 1000);
    }

    fn run_state(s: &crate::stores::Stores) -> (Option<bool>, Vec<String>) {
        s.with_arena(|a| {
            a.current().map_or((None, Vec::new()), |r| {
                (
                    r.redrafting,
                    r.deck
                        .as_deref()
                        .unwrap_or_default()
                        .iter()
                        .map(|d| format!("{}x{}", d.card_id, d.count))
                        .collect(),
                )
            })
        })
    }

    /// CR-26：侧车牌集写入**不得**结束重抽（TS `clearRedrafting: false`）——
    /// 结束重抽只由 Arena.log 的 `finishContains` 负责，否则陈旧侧车帧会提前关掉重抽，
    /// 地下竞技场重抽后退回旧牌组。
    #[test]
    fn sidecar_deck_write_keeps_redrafting() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let now = hm_data::clock::system_now_ms();
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now), false);
            a.begin_redraft(Some(now));
        });
        assert_eq!(run_state(&s).0, Some(true), "前提：重抽中");
        let draft = hm_memory::protocol::ArenaDraft {
            underground_active: Some(true),
            decks: Some(ArenaDecks {
                underground_redraft: Some(slots("CS2_029")),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        let mut st = super::ArenaMemoryDeckApply::default();
        assert!(st.apply(&s, &draft, None, 0), "侧车牌集该写入");
        let (redrafting, deck) = run_state(&s);
        assert_eq!(deck, vec!["CS2_029x2".to_string()]);
        assert_eq!(redrafting, Some(true), "侧车写入不得清掉 redrafting");
    }

    /// CR-27：同一帧侧车牌集被别的来源（开局码 / 日志快照）改写后，下一帧仍要纠正回来——
    /// 去重条件是「与上次写入相同 **且** 轮次当前牌集也相同」（TS 同）。
    #[test]
    fn sidecar_deck_is_rewritten_after_another_source_changed_the_run() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let now = hm_data::clock::system_now_ms();
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now), false);
        });
        let draft = hm_memory::protocol::ArenaDraft {
            underground_active: Some(false),
            decks: Some(ArenaDecks {
                draft: Some(slots("CS2_029")),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        let mut st = super::ArenaMemoryDeckApply::default();
        assert!(st.apply(&s, &draft, None, 0));
        assert_eq!(run_state(&s).1, vec!["CS2_029x2".to_string()]);
        // 别的来源把牌集改了
        s.with_arena(|a| {
            a.apply_authoritative_card_ids(
                &["CS2_213".to_string()],
                hm_data::arena::AuthoritativeDeckOpts {
                    run_id: None,
                    ts: None,
                    clear_redrafting: false,
                    create_run: false,
                    replace: true,
                },
            )
        });
        assert_eq!(run_state(&s).1, vec!["CS2_213x1".to_string()]);
        // 同一侧车帧再来：要纠正回来
        assert!(
            st.apply(&s, &draft, None, 0),
            "轮次牌集已被改写，同指纹也要重写"
        );
        assert_eq!(run_state(&s).1, vec!["CS2_029x2".to_string()]);
        // 这回真的相同：跳过
        assert!(!st.apply(&s, &draft, None, 0));
    }

    /// IR2-I-08（用户裁决 + ⏳ 真机待核）：侧车 `m_draftDeck` 带不带贝阿特丽克丝组卡并入的 10 张复制都要
    /// 读成同一副——按并入前的主牌区比指纹 / 写入：两种口径的同一副牌都不改写轮次牌集（不抬版本号、不来回翻）；
    /// 真的换了牌照常整表替换，写进去的仍是并入前的主牌区。
    #[test]
    fn sidecar_deck_with_or_without_merged_sideboard_copies_reads_as_the_same_deck() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let now = hm_data::clock::system_now_ms();
        let entry = |id: &str, count: i64| hm_core::types::ArenaDeckEntry {
            card_id: id.to_string(),
            count,
        };
        let decoded = hm_data::arena::ArenaDeckDecode {
            slots: vec![entry("JAIL_397", 1), entry("CS2_029", 2)],
            total_cards: 3,
            mapped_cards: 3,
            missing_dbfs: Vec::new(),
            complete: true,
            sideboards: vec![hm_core::types::ArenaSideboardEntry {
                owner_card_id: "JAIL_397".to_string(),
                card_id: "SB_MINI".to_string(),
                count: 1,
                merge_copies: Some(10),
            }],
        };
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(now), false);
            a.bind_decoded_arena_deck("1", "AAEC", &decoded);
        });
        let main = vec!["JAIL_397x1".to_string(), "CS2_029x2".to_string()];
        assert_eq!(run_state(&s).1, main, "前提：开局码的主牌区");
        let frame = |cards: &[(&str, i32)]| hm_memory::protocol::ArenaDraft {
            decks: Some(ArenaDecks {
                draft: Some(DeckSlots {
                    slots: cards
                        .iter()
                        .map(|(id, count)| DeckSlot {
                            card_id: (*id).to_string(),
                            count: *count,
                        })
                        .collect(),
                }),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        let without: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_029", 2)];
        let with: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_029", 2), ("SB_MINI", 10)];
        let mut st = super::ArenaMemoryDeckApply::default();
        let rev = s.arena_revision();
        for (i, cards) in [without, with, with, without].into_iter().enumerate() {
            let _ = st.apply(&s, &frame(cards), None, i as i64);
            assert_eq!(run_state(&s).1, main, "第 {i} 帧：同一副牌不改写轮次牌集");
        }
        assert_eq!(
            s.arena_revision(),
            rev,
            "两种口径之间不来回改写（不抬 arenaRevision）"
        );
        // 真的换了牌（含并入复制的口径）：整表替换，写进去的仍是并入前的主牌区
        let changed: &[(&str, i32)] = &[("JAIL_397", 1), ("CS2_213", 2), ("SB_MINI", 10)];
        assert!(st.apply(&s, &frame(changed), None, 10));
        assert_eq!(
            run_state(&s).1,
            vec!["JAIL_397x1".to_string(), "CS2_213x2".to_string()]
        );
    }

    /// CR-28：Q6 的裁决依据——按「有无轮次 × slots none/empty/nonEmpty × scene」计数，
    /// 首帧（键集合变化）立即发布，之后每 60 s 或出现新键才再发布。
    #[test]
    fn frame_stats_count_by_run_slots_and_scene() {
        use super::{format_arena_deck_frame_stats, ArenaMemoryDeckApply, ARENA_DECK_FRAME_LOG_MS};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = crate::stores::test_stores(dir.path());
        let with_draft = |d: Option<DeckSlots>| hm_memory::protocol::ArenaDraft {
            decks: Some(ArenaDecks {
                draft: d,
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        let mut st = ArenaMemoryDeckApply::default();
        let t0 = 1_000_000;
        // 无轮次、有牌集：只计数不建轮
        assert!(st.apply(&s, &with_draft(Some(slots("CS2_029"))), Some(10), t0));
        assert!(s.with_arena(|a| a.current().is_none()), "绝不建轮");
        let published = st.published().expect("首帧即发布").clone();
        assert_eq!(published["noRun/nonEmpty/scene10"].frames, 1);
        // 同键再来一帧：计数涨，但 60 s 内不重发布
        assert!(!st.apply(
            &s,
            &with_draft(Some(slots("CS2_029"))),
            Some(10),
            t0 + 1_000
        ));
        assert_eq!(
            st.published().expect("快照")["noRun/nonEmpty/scene10"].frames,
            1
        );
        // 有轮次、空 slots、场景未知：新键 → 立即再发布
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(t0), false);
        });
        let empty = DeckSlots { slots: Vec::new() };
        assert!(st.apply(&s, &with_draft(Some(empty)), None, t0 + 2_000));
        let published = st.published().expect("快照").clone();
        assert_eq!(published["noRun/nonEmpty/scene10"].frames, 2);
        assert_eq!(published["run/empty/scene?"].frames, 1);
        // 有 decks 但本模式挑不出牌集：none
        let _ = st.apply(
            &s,
            &with_draft(None),
            Some(10),
            t0 + ARENA_DECK_FRAME_LOG_MS + 2_000,
        );
        let published = st.published().expect("快照").clone();
        let none = &published["run/none/scene10"];
        assert_eq!(
            (none.frames, none.first_ts),
            (1, t0 + ARENA_DECK_FRAME_LOG_MS + 2_000)
        );
        assert_eq!(
            format_arena_deck_frame_stats(&published),
            "noRun/nonEmpty/scene10×2 · run/empty/scene?×1 · run/none/scene10×1"
        );
    }

    /// 汇总日志节流：键数变化立即打，否则满 60 s 才打。
    #[test]
    fn frame_stats_log_throttle() {
        use super::arena_deck_frame_stats_should_log as should;
        assert!(should(0, 0, 1, 0), "首个键");
        assert!(!should(59_999, 0, 1, 1));
        assert!(should(60_000, 0, 1, 1));
        assert!(should(10, 0, 2, 1), "新键立即打");
    }

    /// C1-10：侧车牌集的去重状态与帧计数快照每份存储各一份。原先是两个进程级 static：
    /// 同进程并行的单测（各开各的临时存储）共用一份去重指纹与计数，b 会读到 a 发布的快照。
    #[test]
    fn arena_memory_deck_state_is_per_stores() {
        let (d1, d2) = (
            tempfile::tempdir().expect("临时目录"),
            tempfile::tempdir().expect("临时目录"),
        );
        let a = crate::stores::test_stores(d1.path());
        let b = crate::stores::test_stores(d2.path());
        let draft = hm_memory::protocol::ArenaDraft {
            decks: Some(ArenaDecks {
                draft: Some(slots("CS2_029")),
                ..ArenaDecks::default()
            }),
            ..hm_memory::protocol::ArenaDraft::default()
        };
        assert!(
            super::apply_memory_arena_deck(&a, &draft, Some(10), 1_000_000),
            "首帧：帧计数立即发布"
        );
        let stats = a.arena_deck_frame_stats().expect("a 有计数");
        assert_eq!(stats["noRun/nonEmpty/scene10"].frames, 1);
        assert!(b.arena_deck_frame_stats().is_none(), "b 不受 a 影响");
        // b 自己的第一帧同样是「首帧」（去重 / 节流状态没被 a 推进过）
        assert!(super::apply_memory_arena_deck(
            &b,
            &draft,
            Some(10),
            1_000_000
        ));
        assert_eq!(
            b.arena_deck_frame_stats().expect("b 有计数")["noRun/nonEmpty/scene10"].frames,
            1
        );
    }

    #[cfg(not(windows))]
    #[test]
    fn linux_has_no_hearthstone_pid() {
        assert!(super::hearthstone_pid().is_none());
    }
}
