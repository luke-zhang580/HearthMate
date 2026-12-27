//! 进程内内存读取与跟窗。
//!
//! **不起 `HmReader.exe` 子进程**：`hm-memory` 同时提供 lib，跟窗与内存读取直接在
//! 进程内线程里跑，少一次进程间序列化、少一份 exe、少一套重启逻辑。
//! `HmReader.exe` 仍保留给外部工具。
//!
//! 本模块负责的是**跟窗那一半**（`hsWindow` 帧）：
//!
//! - 150 ms 采样（[`hm_domain::policy::HS_WINDOW_POLL_MS`]），[`hm_memory::WindowTracker`] 只在
//!   `present/frame/client/foreground/minimized/mode` 任一变化时返回 `Some`；
//! - 变化时换算成 DIP 存进 [`crate::context::ShellState::hs_window_vm`]，并按内容指纹缓存
//!   （几何只在内容真变时重算）；指纹变了就 `broadcast()`（状态页「请改无边框窗口」
//!   与对手手牌标记层「未跟窗」不能停在旧值等下一次无关广播）；
//! - 没变的那些拍只刷新新鲜度，`updatedAt` 按 [`HS_WINDOW_STAMP_BUCKET_MS`] 取整
//!   （原样刷新的话热帧指纹每 150 ms 一变，广播去重整个失效）；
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
//! | [`spawn_window_tracker`] | 150 ms（[`hm_domain::policy::HS_WINDOW_POLL_MS`]） | `hs.hsWindow`（DIP）+ 悬浮层几何 |
//! | [`spawn_memory_reader`] | v1 节奏：疑点 5 s / 热态 200 ms / 有关键数据 1 s / 心跳 2 s | `hs.memReader`（**不含 hsWindow**） |
//!
//! `hsWindow` 不放进 `memReader` 上线
//! （免得同一帧窗口出现两份、且一份是物理像素）。跟窗只需要 pid，不需要附着 mono，
//! 因此保持独立：炉石刚启动、mono 还没加载时悬浮层就已经能贴上去了。
//!
//! # 待真机复验（Windows）
//!
//! - 采样需要炉石进程 pid：`hm_memory::proc` 的进程枚举只在 Windows 上有实现；
//! - DPI 换算：`hs.hsWindow` 按炉石窗口自己的 DPI 换成 DIP（状态页 / 渲染层用）；悬浮层跟窗
//!   直接下发炉石客户区的物理像素（见 [`crate::policy::overlay_placement`]），
//!   混合 DPI 多显示器下要在真机核对；
//! - 附着失败（权限 / 杀软）时按「读不到窗口」处理，悬浮层回落显示器工作区。

use tauri::{AppHandle, Manager as _};

use crate::context::AppContext;
use hm_domain::policy;

/// `hs.hsWindow.updatedAt` 的取整粒度（同 `loopHealth.lastTickAt` 的做法）。
///
/// 新鲜度判定是 15 s（[`policy::HS_WINDOW_STALE_MS`]），取整后实际容忍 10–15 s，够用；
/// 而热帧指纹最多每 5 s 因它变一次。
pub const HS_WINDOW_STAMP_BUCKET_MS: i64 = 5_000;

fn hs_window_stamp(now: i64) -> i64 {
    now - now.rem_euclid(HS_WINDOW_STAMP_BUCKET_MS)
}

/// 起跟窗采样线程。
///
/// **不受 `memoryReaderEnabled` 门控**：跟窗只用 Win32 窗口 API（`EnumWindows` /
/// `GetClientRect` / `GetForegroundWindow` / `IsIconic` …，见 [`hm_memory::window`]），pid 来自
/// 进程探测循环（[`hearthstone_pid`]：进程快照 + 窗口枚举），全程不打开炉石进程、不读内存。
/// 旧实现关掉内存读取就连跟窗 / 失焦隐藏一起停掉：Alt-Tab 到浏览器时悬浮层仍盖在上面。
///
/// 每拍经 [`crate::supervise::Supervisor::tick`] 隔离 panic，panic 后退避并换一个
/// 全新的 [`hm_memory::WindowTracker`]。
pub fn spawn_window_tracker(app: &AppHandle) {
    use crate::supervise::{LoopId, Tick};
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut tracker = hm_memory::WindowTracker::new();
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(policy::HS_WINDOW_POLL_MS));
        // 休眠唤醒 / 退避后不补拍：默认 Burst 会一口气连采一串过期的窗口帧
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            if ctx.with(|c| c.is_quitting) {
                return;
            }
            let now = hm_data::clock::system_now_ms();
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
    // 跟窗与 `memoryReaderEnabled` 解耦——关掉内存读取只停内存读取线程，这里照常采样
    // 前台是自家悬浮层 / 面板时按「炉石在前台」算。先于跟窗帧更新——
    // 炉石失焦（被用户点中的独立面板抢走）的那一帧和这个结论要在同一次显隐刷新里生效
    let own_fg = policy::foreground_is_own_overlay(
        crate::window_handles::foreground_window_handle(),
        &ctx.own_overlay_hwnds(),
    );
    let own_fg_changed = ctx.with(|c| {
        let changed = c.own_overlay_foreground != own_fg;
        c.own_overlay_foreground = own_fg;
        changed
    });
    // pid 解析比跟窗贵得多（进程快照 + 模块扫描）：复用进程探测循环 2 s 一次的结果
    // （探测独立于本开关；此前这里自己每 13 拍解析一次）
    let pid = match ctx.with(window_tracker_step) {
        TrackerStep::Poll(pid) => pid,
        // 炉石没在跑：与上面同理，清掉上一帧
        TrackerStep::Cleared { had } => {
            if had {
                tracker.reset();
                crate::overlay::update_overlay_visibility(handle);
                crate::bus::broadcast(handle);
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
            crate::bus::broadcast(handle);
        }
        return;
    };
    // 窗口帧自带 GetDpiForWindow 结果；跨显示器时必须按炉石窗口自己的 DPI
    // 投影状态，不能沿用 overlay 尚未移动前所在显示器的 scale factor。
    let scale = hs_window_scale_factor(&frame, overlay_scale_factor(handle));
    let changed = ctx.with(|c| apply_window_frame(c, frame, scale, now));
    crate::overlay::update_overlay_visibility(handle);
    if changed {
        // 窗口真变了（移动 / 缩放 / 前后台 / 全屏切换）：推一帧
        crate::bus::broadcast(handle);
    }
}

/// 跟窗一拍的门控：只看进程探测循环给的 `hs_pid`，**不看 `memoryReaderEnabled`**——
/// 关掉内存读取只停内存读取线程，跟窗 / 失焦隐藏照常。跟窗要加任何门控都加在这里或
/// [`window_tracker_step`]，由 `window_tracking_is_decoupled_from_the_memory_reader_switch` 钉住。
pub(crate) fn window_tracking_pid(c: &crate::context::ShellState) -> Option<u32> {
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
/// 与 `memoryReaderEnabled` 无关——关掉内存读取仍采样、不清帧
/// （由 `window_tracking_is_decoupled_from_the_memory_reader_switch` 驱动本函数钉住）。
pub(crate) fn window_tracker_step(c: &mut crate::context::ShellState) -> TrackerStep {
    match window_tracking_pid(c) {
        Some(pid) => TrackerStep::Poll(pid),
        None => TrackerStep::Cleared {
            had: clear_window_frame(c),
        },
    }
}

/// 一帧跟窗结果写进 `Ctx`；返回 `hs.hsWindow` 的内容是否变了（变了调用方 `broadcast()`）。
///
/// 几何按内容指纹缓存，`updatedAt` 按 [`HS_WINDOW_STAMP_BUCKET_MS`] 取整。
pub(crate) fn apply_window_frame(
    c: &mut crate::context::ShellState,
    frame: hm_memory::protocol::HsWindow,
    scale: f64,
    now: i64,
) -> bool {
    let key = crate::policy::hs_window_fingerprint(Some(&frame));
    let changed = key != c.hs_window_key;
    if changed {
        c.hs_window_key = key;
        c.hs_window_vm = crate::policy::hs_window_to_vm(
            Some(&frame),
            |r| hm_contract::types::DipRect {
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
/// 指纹一并复位成「从没采过」的哨兵（同 `Ctx` 的初值）：只清 VM 不清指纹的话，
/// pid 恢复后同一几何的帧被 [`apply_window_frame`] 判成「没变」，VM 一直是 None。
pub(crate) fn clear_window_frame(c: &mut crate::context::ShellState) -> bool {
    let had = c.hs_window.is_some();
    c.hs_window = None;
    c.hs_window_vm = None;
    c.hs_window_key = "\u{0}".to_string();
    had
}

/// 悬浮层所在显示器的缩放系数（物理 → 逻辑）。读不到按 1.0。
fn overlay_scale_factor(app: &AppHandle) -> f64 {
    crate::window_handles::overlay_window(app)
        .or_else(|| crate::window_handles::main_window(app))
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

fn refresh_hs_window_timestamp(vm: &mut Option<hm_contract::types::HsWindowVM>, now: i64) {
    if let Some(vm) = vm {
        vm.updated_at = hs_window_stamp(now);
    }
}

/// 炉石进程 pid（进程探测循环与跟窗共用）。
///
/// 走 [`hm_memory::proc::find_hearthstone_pid`]：只做进程快照（按进程名）与顶层窗口枚举，
/// **不打开进程、不枚举模块、不读内存**，所以关掉内存读取后进程探测与跟窗仍在，也不再每 2 s
/// 以 `PROCESS_VM_READ` 打开一次游戏进程。旧实现走 `find_hearthstone`（附着判定：OpenProcess +
/// 模块枚举），只是为了拿 pid。闪屏期（mono 还没加载）同样给出 pid。
///
/// 直接是它的别名（不写函数体，拿 pid 就不可能改走附着判定）；非 Windows 上
/// hm-memory 的占位实现返回「找不到」而非 panic。
pub use hm_memory::proc::find_hearthstone_pid as hearthstone_pid;

/* ─────────────────────── 内存读取线程 ─────────────────────── */

/// 关掉时的空转节拍：线程常驻，用户在设置页来回扳开关不会反复起线程。
const DISABLED_IDLE_MS: u64 = 500;

/// 起进程内的内存读取线程。
///
/// 线程内先 `App::new(embedded_table())`，之后按 `ReaderCadence` 到期 `capture()` 一帧。
/// 节奏按 v1：疑点 5 s / 热态 200 ms / 有关键数据 1 s / 否则 2 s 心跳
/// （[`hm_memory::sched::full_interval_ms`]，排程事实取侧车同一份 [`hm_memory::runner::SampleFacts`]）；
/// 两次采样之间按 ≤500 ms 的切片睡眠，只为及时响应退出与开关。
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
    let mut reader = hm_memory::runner::App::new(hm_memory::offsets::embedded_table());
    let mut cadence = ReaderCadence::new();
    let start = std::time::Instant::now();
    let mut st = TickState {
        was_enabled: true,
        log: MemLog::default(),
        hover_anchor: None,
        last_gameplay_frame: None,
        last_hover: None,
    };
    loop {
        let Some(ctx) = app.try_state::<AppContext>() else {
            std::thread::sleep(std::time::Duration::from_millis(DISABLED_IDLE_MS));
            continue;
        };
        if ctx.with(|c| c.is_quitting) {
            return;
        }
        // 每拍隔离 panic：panic 后退避，并换一个全新的 reader（附着 / 类表缓存从头来）
        let tick = ctx.supervisor().tick(
            LoopId::MemoryReader,
            hm_data::clock::system_now_ms(),
            || memory_reader_tick(app, &mut reader, &mut cadence, &mut st, start),
        );
        let wait = match tick {
            Tick::Ok(wait) => wait,
            Tick::Panicked { backoff_ms } => {
                reader = hm_memory::runner::App::new(hm_memory::offsets::embedded_table());
                cadence = ReaderCadence::new();
                st.log = MemLog::default();
                st.hover_anchor = None;
                st.last_gameplay_frame = None;
                st.last_hover = None;
                // 读取线程出错不等于游戏关了拼装界面：撤掉内存那一份拼装快照，但不标「隐藏」，
                // 日志侧的发现选择照常显示
                ctx.engine().clear_assembly();
                crate::bus::broadcast(app);
                backoff_ms
            }
        };
        std::thread::sleep(std::time::Duration::from_millis(wait));
    }
}

/// 一帧 → `hs.memReader`（进程内读取线程用；换算见 [`crate::engine::frame_to_mem_reader`]）。
///
/// `offsetsSuspect` 取 reader 的锁存值（`hm_memory::runner::App::offsets_suspect`）：
/// 帧上的 `diag = offsets-suspect` 是一次性诊断，只挂在起疑的那一帧上——要锁存到关键字段恢复
/// 为止，按当帧推导的话下一帧就把提示清掉，状态页 / 竞技场舞台只闪一下。未附着的帧不谈偏移失配。
pub(crate) fn mem_reader_vm(
    frame: &hm_memory::Frame,
    suspect_latched: bool,
) -> hm_contract::types::MemReaderVM {
    let mut vm = crate::engine::frame_to_mem_reader(frame);
    if frame.attached && suspect_latched {
        vm.offsets_suspect = Some(true);
        // 疑点锁存期间读出的卡 id 同样不采信
        crate::engine::drop_untrusted_reads(&mut vm);
    }
    vm
}

/// 一帧 → 交给引擎的两份输入：`hs.memReader` 与投给 `ArenaStore` 的侧车牌集
/// （[`crate::engine::Engine::set_mem_reader`] 的两个参数）。
///
/// 偏移疑点期间（当帧 `diag` 或锁存，即 `vm.offsets_suspect == Some(true)`）牌集**不交**：
/// [`mem_reader_vm`] 只清了 VM 里的候选 / 商店 / 悬停卡，而 `arena_draft.decks`
/// 会经 [`hm_data::arena::memory_deck::ArenaMemoryDeckApply::apply`] 整表替换进行中轮次的牌组并落盘、`underground_active`
/// 会回写轮次模式——偏移失准时读到的「像 id」的垃圾串写进 `ArenaStore` 比显示错候选更重。
/// 引擎那边 `set_mem_reader(.., None)` 不覆盖上一份尚未取走的可信牌集。
pub(crate) fn mem_reader_inputs(
    frame: &hm_memory::Frame,
    suspect_latched: bool,
) -> (
    hm_contract::types::MemReaderVM,
    Option<hm_memory::protocol::ArenaDraft>,
) {
    let vm = mem_reader_vm(frame, suspect_latched);
    let arena_deck = if vm.offsets_suspect == Some(true) {
        None
    } else {
        frame.arena_draft.clone()
    };
    (vm, arena_deck)
}

/// 睡眠切片的下限（同侧车 `Scheduler::sleep_ms` 的 10 ms）：不空转。
const MIN_SLEEP_SLICE_MS: u64 = 10;
/// 对局前台轻量级悬停快采间隔（45 ms ≈ 22 Hz）：仅读当前悬停卡与拼装界面，不扫段位与选秀。
const GAMEPLAY_HOVER_POLL_MS: u64 = 45;

/// 内存读取线程的采样节拍。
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
    pub(crate) fn note_sample(&mut self, now: u64, facts: hm_memory::runner::SampleFacts) {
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

/// 读取线程跨拍的本地状态：开关上一拍的值 + 诊断日志的去重状态 + 对局轻量快采基线。
struct TickState {
    was_enabled: bool,
    log: MemLog,
    hover_anchor: Option<HoverAnchorSample>,
    last_gameplay_frame: Option<hm_memory::Frame>,
    last_hover: Option<(Option<String>, Option<hm_contract::types::CardQueryContext>)>,
}

struct HoverAnchorSample {
    card_id: String,
    context: Option<hm_contract::types::CardQueryContext>,
    geometry: policy::OverlayGeom,
    point: [f64; 2],
}

fn sample_hover_anchor(
    vm: &mut hm_contract::types::MemReaderVM,
    previous: &mut Option<HoverAnchorSample>,
    geometry: Option<policy::OverlayGeom>,
) {
    let hover_key = vm
        .hover_card_id
        .as_ref()
        .filter(|id| !id.is_empty())
        .cloned()
        .or_else(|| {
            vm.hover_context
                .as_ref()
                .and_then(|c| c.entity_id)
                .map(|eid| format!("eid:{eid}"))
        });
    let (Some(card_id), Some(geometry)) = (
        hover_key,
        geometry.filter(|g| g.visible && g.width > 0 && g.height > 0),
    ) else {
        *previous = None;
        return;
    };
    if let Some(sample) = previous
        .as_ref()
        .filter(|s| s.card_id == card_id && s.context == vm.hover_context && s.geometry == geometry)
    {
        vm.hover_anchor = Some(sample.point);
        return;
    }
    *previous = crate::overlay::cursor_position().and_then(|(x, y)| {
        let raw = [
            (x - f64::from(geometry.x)) / f64::from(geometry.width),
            (y - f64::from(geometry.y)) / f64::from(geometry.height),
        ];
        raw.iter()
            .all(|n| (-0.08..=1.08).contains(n))
            .then(|| HoverAnchorSample {
                card_id,
                context: vm.hover_context.clone(),
                geometry,
                point: [raw[0].clamp(0.0, 1.0), raw[1].clamp(0.0, 1.0)],
            })
    });
    vm.hover_anchor = previous.as_ref().map(|sample| sample.point);
}

/// 悬停卡有无翻转每次附着最多记几行（对局里悬停翻转很频繁，只留开头几次够判断「读没读到」）。
const HOVER_FLIP_LOG_MAX: u32 = 12;
/// `netMiss` / `hoverMiss` 诊断串变化每次附着最多记几行（读错步长时串可能抖动）；`assembleMiss`
/// 另有一份同样大小的额度——拼装界面一动就可能读中变化，不能挤掉段位 / 悬停的诊断。
const MISS_LOG_MAX: u32 = 8;

/// 诊断日志比对的帧字段：（场景, 段位串, 战棋分, Duo 分）。
type FieldFacts = (Option<i64>, Option<String>, Option<i64>, Option<i64>);

/// 内存读取的诊断日志，用于区分「侧车没读到」与「读到了但宿主 / 渲染层丢了」。
/// 附着 / 断开 / 偏移疑点翻转 / 帧字段变化时各记一行，不逐帧写；
/// 段位与战棋分写原值（不含战网名），悬停卡只记有无。
#[derive(Debug, Default)]
pub(crate) struct MemLog {
    attached: Option<u32>,
    suspect: bool,
    /// 上次记下的帧字段
    fields: Option<FieldFacts>,
    /// 上次记下的悬停（帧里有, 宿主采信）
    hover: (bool, bool),
    hover_flips: u32,
    net_miss: Option<String>,
    hover_miss: Option<String>,
    /// 上次记下的拼装未命中，读中变化类已归并（[`hm_memory::hs::assemble_miss_kind`]）
    assemble_miss: Option<String>,
    miss_lines: u32,
    assemble_lines: u32,
}

/// 「有 / 无」与原值：`Some(v)` → `v`，`None` → `无`。
fn or_none<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or_else(|| "无".to_string(), |v| v.to_string())
}

impl MemLog {
    /// 记一拍；返回这一拍该写的日志行（调用方写 `tracing`，便于单测断言）。
    pub(crate) fn note(
        &mut self,
        frame: &hm_memory::Frame,
        vm: &hm_contract::types::MemReaderVM,
        attach: Option<(u32, String, String)>,
        suspect: bool,
    ) -> Vec<String> {
        let mut out = Vec::new();
        let pid = attach.as_ref().map(|a| a.0);
        if pid != self.attached {
            out.push(match &attach {
                Some((pid, unity, offsets)) => {
                    format!("[memory] 已附着炉石进程：pid={pid}，unity={unity}，偏移表={offsets}")
                }
                None => "[memory] 已断开炉石进程（未运行、权限不足或已退出）".to_string(),
            });
            *self = MemLog {
                attached: pid,
                ..MemLog::default()
            };
        }
        if pid.is_none() {
            return out;
        }
        if suspect != self.suspect {
            self.suspect = suspect;
            out.push(if suspect {
                "[memory] 偏移疑似失配：连续多帧读不到关键数据，卡号类读数暂不采信".to_string()
            } else {
                "[memory] 偏移疑点解除：关键数据恢复".to_string()
            });
        }
        let fields = (vm.scene, vm.rank.clone(), vm.bg_rating, vm.bg_duos_rating);
        if self.fields.as_ref() != Some(&fields) {
            out.push(format!(
                "[memory] 帧字段变化：场景={}，段位={}，战棋分={}，Duo 分={}，悬停卡={}",
                or_none(fields.0),
                or_none(fields.1.as_deref()),
                or_none(fields.2),
                or_none(fields.3),
                if vm.hover_card_id.is_some() {
                    "有"
                } else {
                    "无"
                },
            ));
            self.fields = Some(fields);
        }
        let hover = (frame.hover_card.is_some(), vm.hover_card_id.is_some());
        if hover != self.hover {
            self.hover = hover;
            self.hover_flips += 1;
            if self.hover_flips <= HOVER_FLIP_LOG_MAX {
                let state = match hover {
                    (true, true) => "有",
                    (true, false) => "有（宿主未采信：卡号形状不符或偏移疑点）",
                    _ => "无",
                };
                let tail = if self.hover_flips == HOVER_FLIP_LOG_MAX {
                    "，此后本次附着不再记"
                } else {
                    ""
                };
                out.push(format!(
                    "[memory] 悬停卡：{state}（本次附着第 {} 次变化{tail}）",
                    self.hover_flips
                ));
            }
        }
        for (label, now, last) in [
            ("段位 / 战棋分未读全", &frame.net_miss, &mut self.net_miss),
            (
                "对局中悬停卡读取未命中",
                &frame.hover_miss,
                &mut self.hover_miss,
            ),
        ] {
            if now.is_some() && now != last {
                last.clone_from(now);
                if self.miss_lines < MISS_LOG_MAX {
                    self.miss_lines += 1;
                    out.push(format!("[memory] {label}：{}", or_none(now.as_deref())));
                }
            }
        }
        let assemble = frame
            .assemble_miss
            .as_deref()
            .map(hm_memory::hs::assemble_miss_kind);
        if assemble.is_some() && assemble != self.assemble_miss.as_deref() {
            self.assemble_miss = assemble.map(str::to_owned);
            if self.assemble_lines < MISS_LOG_MAX {
                self.assemble_lines += 1;
                out.push(format!(
                    "[memory] 拼装界面读取未命中：{}",
                    or_none(assemble)
                ));
            }
        }
        out
    }
}

/// 对局处于前台时将睡眠切片压到 [`GAMEPLAY_HOVER_POLL_MS`]，确保手牌与场面悬停即时检出；切到后台时回落常规切片。
fn gameplay_fast_sleep_ms(ctx: &AppContext, st: &TickState, base_wait: u64) -> u64 {
    if st.last_gameplay_frame.is_none() {
        return base_wait;
    }
    let active = ctx.with(|c| {
        c.hs_window.as_ref().and_then(|w| w.foreground) != Some(false) || c.own_overlay_foreground
    });
    if active {
        base_wait.clamp(MIN_SLEEP_SLICE_MS, GAMEPLAY_HOVER_POLL_MS)
    } else {
        base_wait
    }
}

/// 将一帧（完整帧或对局悬停快采合成帧）送入引擎并在悬停变化时立刻投递热帧。
fn publish_memory_frame(
    app: &AppHandle,
    ctx: &AppContext,
    reader: &hm_memory::runner::App,
    st: &mut TickState,
    frame: &hm_memory::Frame,
    include_arena_deck: bool,
) {
    let suspect = reader.offsets_suspect();
    let assembly_identity = ctx.engine().facts();
    let (mut vm, arena_deck) = if include_arena_deck {
        mem_reader_inputs(frame, suspect)
    } else {
        (mem_reader_vm(frame, suspect), None)
    };
    let tracks_hover_entity = vm.hover_card_id.is_some()
        || frame.hover_entity.is_some_and(|e| {
            matches!(
                e.zone,
                Some(hm_memory::protocol::ZONE_SECRET | hm_memory::protocol::ZONE_HAND)
            )
        });
    if tracks_hover_entity && frame.scene == Some(hm_memory::hs::SCENE_GAMEPLAY) {
        if let (Some(entity), Some(local), Some(started)) = (
            frame.hover_entity,
            assembly_identity.local_player_id,
            assembly_identity.assembly_match_started_at,
        ) {
            use hm_contract::types::{CardQueryContext, MatchSide};
            vm.hover_context = Some(CardQueryContext {
                side: if i64::from(entity.controller) == local {
                    MatchSide::Me
                } else {
                    MatchSide::Opp
                },
                entity_id: Some(i64::from(entity.id)),
                match_started_at: started,
            });
        }
    }
    sample_hover_anchor(&mut vm, &mut st.hover_anchor, ctx.overlay_geom());
    for line in st.log.note(frame, &vm, reader.attach_info(), suspect) {
        tracing::info!("{line}");
    }

    let current_hover = (vm.hover_card_id.clone(), vm.hover_context.clone());
    let hover_changed = st.last_hover.as_ref() != Some(&current_hover);
    st.last_hover = Some(current_hover);

    let assembly = assembly_update(
        frame,
        vm.offsets_suspect != Some(true),
        assembly_identity.assembly_match_started_at,
        assembly_identity.assembly_generation,
    );
    let assembly_changed = match assembly {
        AssemblyUpdate::Shown(state) => ctx.engine().set_assembly(Some(state)),
        AssemblyUpdate::Hidden => ctx.engine().set_assembly(None),
        AssemblyUpdate::Unknown => false,
    };
    let changed = assembly_changed | ctx.engine().set_memory(Some(vm), arena_deck);
    if changed {
        if hover_changed || assembly_changed {
            crate::bus::flush_now(app);
        } else {
            crate::bus::broadcast(app);
        }
    }
}

/// 内存读取的一拍；返回距下一拍该睡多久。
fn memory_reader_tick(
    app: &AppHandle,
    reader: &mut hm_memory::runner::App,
    cadence: &mut ReaderCadence,
    st: &mut TickState,
    start: std::time::Instant,
) -> u64 {
    let Some(ctx) = app.try_state::<AppContext>() else {
        return DISABLED_IDLE_MS;
    };
    if !ctx.read_settings(|c| c.settings.flag("memoryReaderEnabled")) {
        // 关掉时把上一帧整体丢弃（回到未附着）
        if st.was_enabled {
            st.was_enabled = false;
            st.log = MemLog::default();
            st.hover_anchor = None;
            st.last_gameplay_frame = None;
            st.last_hover = None;
            // 同时放掉附着（关闭对炉石进程的 VM_READ 句柄）——关掉就是真的不碰游戏进程了；
            // 重新打开时从头附着，并立刻采样
            *reader = hm_memory::runner::App::new(hm_memory::offsets::embedded_table());
            *cadence = ReaderCadence::new();
            // 只给引擎线程排一条命令，不进 `Ctx`
            let changed = ctx.engine().set_memory(None, None);
            if changed {
                crate::bus::broadcast(app);
            }
        }
        return DISABLED_IDLE_MS;
    }
    st.was_enabled = true;

    let now = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    if !cadence.due(now) {
        if st.last_gameplay_frame.is_some() {
            let active = ctx.with(|c| {
                c.hs_window.as_ref().and_then(|w| w.foreground) != Some(false)
                    || c.own_overlay_foreground
            });
            if active {
                if let Some(sample) = reader.capture_gameplay_hover() {
                    let unchanged = st.last_gameplay_frame.as_ref().is_some_and(|prev| {
                        prev.hover_card == sample.hover_card
                            && prev.hover_entity == sample.hover_entity
                            && prev.assemble == sample.assemble
                            && prev.assemble_miss == sample.assemble_miss
                    });
                    if !unchanged {
                        if let Some(mut synth) = st.last_gameplay_frame.clone() {
                            synth.hover_card = sample.hover_card;
                            synth.hover_entity = sample.hover_entity;
                            synth.hover_miss = sample.hover_miss;
                            synth.assemble = sample.assemble;
                            synth.assemble_miss = sample.assemble_miss;
                            publish_memory_frame(app, &ctx, reader, st, &synth, false);
                            st.last_gameplay_frame = Some(synth);
                        }
                    }
                } else {
                    st.last_gameplay_frame = None;
                }
            }
        }
        return gameplay_fast_sleep_ms(&ctx, st, cadence.sleep_ms(now));
    }
    // 采样在锁外做（`ReadProcessMemory` 是阻塞系统调用，锁内不做 IO）
    let frame = reader.capture(now);
    // 附着那条由下面的内存日志经 `attach_info` 记，这里只补扫表一类当拍才知道的诊断
    for d in reader.diagnostics() {
        if !matches!(d, hm_memory::runner::Diagnostic::Attached { .. }) {
            tracing::warn!("[memory] {d}");
        }
    }
    // 疑点取锁存值——提示与 5 s 退避都要撑到关键数据恢复或脱离进程（侧车同口径）
    let suspect = reader.offsets_suspect();
    st.last_gameplay_frame =
        (frame.attached && !suspect && frame.scene == Some(hm_memory::hs::SCENE_GAMEPLAY))
            .then(|| frame.clone());
    let facts = reader.sample_facts(&frame);
    publish_memory_frame(app, &ctx, reader, st, &frame, true);

    cadence.note_sample(now, facts);
    gameplay_fast_sleep_ms(&ctx, st, cadence.sleep_ms(now))
}

/// 一帧对拼装界面说了什么。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AssemblyUpdate {
    /// 读到可见、未遮蔽的我方拼装界面
    Shown(hm_core::tracker::live_assemble::LiveAssembly),
    /// 对局中读成功、界面不可见（关闭 / 遮蔽 / 对方的）：引擎把这次选择记为隐藏
    Hidden,
    /// 没读、读失败、帧不可信或绑不上当前局：不碰引擎，上一份快照按 1.5 s 过期。未附着与偏移
    /// 疑点由引擎的 `set_mem_reader` 另行撤销
    Unknown,
}

/// 一帧 → 拼装输入。`trusted` = 帧可采信（偏移疑点以外）；局时间与代次取自采样**之前**的引擎事实。
pub(crate) fn assembly_update(
    frame: &hm_memory::Frame,
    trusted: bool,
    match_started_at: Option<i64>,
    generation: u64,
) -> AssemblyUpdate {
    if !(frame.attached && trusted) {
        return AssemblyUpdate::Unknown;
    }
    match (&frame.assemble, &frame.assemble_miss) {
        (Some(_), _) => live_assembly_input(frame, match_started_at, generation)
            .map_or(AssemblyUpdate::Unknown, AssemblyUpdate::Shown),
        (None, None) if frame.scene == Some(hm_memory::hs::SCENE_GAMEPLAY) => {
            AssemblyUpdate::Hidden
        }
        _ => AssemblyUpdate::Unknown,
    }
}

fn live_assembly_input(
    frame: &hm_memory::Frame,
    match_started_at: Option<i64>,
    generation: u64,
) -> Option<hm_core::tracker::live_assemble::LiveAssembly> {
    use hm_core::tracker::live_assemble::{LiveAssembleEntity, LiveAssembly};
    let s = frame.assemble.as_ref()?;
    let entity = |c: &hm_memory::protocol::AssembleEntity| LiveAssembleEntity {
        entity_id: i64::from(c.entity_id),
        controller: i64::from(c.controller),
        card_id: c.card_id.clone(),
        halves: c.halves.map(i64::from),
        target_id: i64::from(c.target_id),
    };
    Some(LiveAssembly {
        match_started_at: match_started_at.filter(|n| *n > 0)?,
        generation,
        choice_id: i64::from(s.choice_id),
        source_entity_id: i64::from(s.source_entity_id),
        target: entity(&s.target),
        choices: s.choices.iter().map(entity).collect(),
        selected_entity_id: s.selected_entity_id.map(i64::from),
        hovered: s.hovered.map(|h| (i64::from(h.entity_id), h.half)),
    })
}

/* ─────────────────── 内存侧车的竞技场权威牌集 ─────────────────── */

// 侧车牌集的挑选、帧计数与套用在 [`crate::arena_mem_deck`]。

/// `memoryReaderEnabled` 改动时的钩子。
///
/// 内存读取线程自己每拍读设置，所以这里只需要立刻刷新一次悬浮层，不必等下一拍。
/// 跟窗 / 失焦隐藏不随这个开关变（见 [`spawn_window_tracker`]）。
pub fn sync_memory_reader(app: &AppHandle) {
    crate::overlay::update_overlay_visibility(app);
}

#[cfg(test)]
mod tests {
    /// 跟窗一拍的门控只看进程探测给的 pid，与 `memoryReaderEnabled` 解耦——关掉内存读取
    /// 仍能跟窗 / 失焦隐藏；pid 来源 `hearthstone_pid` 就是 hm-memory 不打开进程的
    /// `find_hearthstone_pid` 的别名（`pub use`，没有函数体可漂移；该函数体由 hm-memory
    /// `pid_lookup_never_opens_the_process` 守着）。驱动 `window_tracker_tick` 的前半段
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
        app.with_settings_mut(|c| c.settings.set(&off))
            .expect("关掉内存读取");
        assert!(!app.read_settings(|c| c.settings.flag("memoryReaderEnabled")));
        // 上一帧还在（跟着窗）：关掉内存读取后的这一拍仍要采样，不能清帧
        app.with(|c| {
            c.hs_pid = Some(4242);
            c.hs_window = Some(hm_memory::protocol::HsWindow {
                present: true,
                pid: Some(4242),
                ..Default::default()
            });
            c.hs_window_vm = Some(hm_contract::types::HsWindowVM::default());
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

    /// 进程内采样周期与侧车逐值一致（`sched::full_interval_ms`：疑点 5 s / 热态 200 ms /
    /// 关键数据 1 s / 心跳 2 s），线程睡眠只是 ≤500 ms 的切片（及时响应退出与开关）。旧实现把周期
    /// 截到 ≤500 ms：未附着时每 500 ms 做一次进程快照并尝试附着，补丁日偏移失配时每 500 ms 整表扫类
    /// （侧车 5 s 一次）。REVIEW §4.1 第 9 条从「待真机」改成代码门禁。
    #[test]
    fn reader_cadence_matches_the_sidecar_intervals() {
        use super::{ReaderCadence, DISABLED_IDLE_MS};
        use hm_memory::runner::SampleFacts;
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

    /// 排程事实取侧车同一份判定。对局中只有 `assembleMiss` 的帧（界面开着、这一帧
    /// 没读成）仍按 200 ms 采下一帧，1.5 s 的拼装快照不会在两次采样之间过期；悬停卡算关键数据。
    #[test]
    fn an_assembly_miss_keeps_the_hot_cadence() {
        use super::ReaderCadence;
        const T0: u64 = 10_000;
        let reader = hm_memory::runner::App::new(hm_memory::offsets::embedded_table());
        let next_due = |frame: &hm_memory::Frame| {
            let mut c = ReaderCadence::new();
            c.note_sample(T0, reader.sample_facts(frame));
            (T0..).find(|now| c.due(*now)).map(|now| now - T0)
        };
        let mut miss = hm_memory::Frame::attached(1);
        miss.scene = Some(hm_memory::hs::SCENE_GAMEPLAY);
        miss.assemble_miss = Some("assemble:choicesChanged".into());
        assert_eq!(next_due(&miss), Some(hm_memory::sched::HOT_MS));
        miss.assemble_miss = Some("assemble:class".into());
        assert_eq!(
            next_due(&miss),
            Some(hm_memory::sched::CRITICAL_MS),
            "读取器缺类不是界面开着"
        );
        let mut hover = hm_memory::Frame::attached(1);
        hover.hover_card = Some("CS2_029".into());
        assert!(reader.sample_facts(&hover).has_critical);
    }

    const AT: i64 = 36_000_000;

    fn assemble_state() -> hm_memory::protocol::AssembleState {
        use hm_memory::protocol::{AssembleEntity, AssembleState};
        let entity = |entity_id, halves, target_id| AssembleEntity {
            entity_id,
            controller: 1,
            card_id: "TIME_037".into(),
            halves,
            target_id,
        };
        AssembleState {
            choice_id: 7,
            source_entity_id: 70,
            target: entity(70, [0, 0], 0),
            choices: vec![entity(91, [1, 0], 70), entity(90, [0, 1], 70)],
            selected_entity_id: None,
            hovered: None,
        }
    }

    fn gameplay_frame(
        assemble: Option<hm_memory::protocol::AssembleState>,
        miss: Option<&str>,
    ) -> hm_memory::Frame {
        hm_memory::Frame {
            scene: Some(hm_memory::hs::SCENE_GAMEPLAY),
            assemble,
            assemble_miss: miss.map(str::to_owned),
            ..hm_memory::Frame::attached(1)
        }
    }

    /// 读成功且界面不可见才是「隐藏」；读失败、没读、帧不可信或绑不上当前局都是「不知道」，
    /// 不碰引擎里的拼装状态。
    #[test]
    fn assembly_update_separates_hidden_from_unknown() {
        use super::{assembly_update, AssemblyUpdate};
        let update = |f: &hm_memory::Frame| assembly_update(f, true, Some(AT), 3);
        match update(&gameplay_frame(Some(assemble_state()), None)) {
            AssemblyUpdate::Shown(s) => {
                assert_eq!((s.match_started_at, s.generation, s.choice_id), (AT, 3, 7));
                assert_eq!(s.choices.len(), 2);
            }
            other => panic!("读到界面：{other:?}"),
        }
        assert!(
            matches!(
                update(&gameplay_frame(
                    Some(assemble_state()),
                    Some("assemble:hover:state")
                )),
                AssemblyUpdate::Shown(_)
            ),
            "悬停链路断了，候选照用"
        );
        assert_eq!(
            update(&gameplay_frame(None, Some("assemble:choicesChanged"))),
            AssemblyUpdate::Unknown,
            "读失败不是隐藏"
        );
        assert_eq!(update(&gameplay_frame(None, None)), AssemblyUpdate::Hidden);
        let unread = hm_memory::Frame {
            scene: None,
            ..gameplay_frame(None, None)
        };
        assert_eq!(
            update(&unread),
            AssemblyUpdate::Unknown,
            "场景没读到就没读拼装"
        );
        assert_eq!(
            update(&hm_memory::Frame::detached(Some(1))),
            AssemblyUpdate::Unknown
        );
        for frame in [
            gameplay_frame(Some(assemble_state()), None),
            gameplay_frame(None, None),
        ] {
            assert_eq!(
                assembly_update(&frame, false, Some(AT), 3),
                AssemblyUpdate::Unknown,
                "偏移疑点期的帧不可信"
            );
        }
        assert_eq!(
            assembly_update(&gameplay_frame(Some(assemble_state()), None), true, None, 3),
            AssemblyUpdate::Unknown,
            "绑不上当前局"
        );
    }

    /// 「读到 → 读失败 → 读到」三帧经引擎，日志侧发现面板一直在、一直是拼装视图；读成功且
    /// 界面不可见才把这次选择藏起来。
    #[test]
    fn a_failed_read_between_two_reads_keeps_the_assembly_panel() {
        use super::{assembly_update, AssemblyUpdate};
        let mut engine = assembly_choice_engine();
        let feed = |engine: &mut crate::engine::Engine, frame: &hm_memory::Frame| {
            let t = engine.tracker();
            match assembly_update(frame, true, t.match_started_at(), t.assembly_generation()) {
                AssemblyUpdate::Shown(state) => engine.set_live_assembly(Some(state)),
                AssemblyUpdate::Hidden => engine.set_live_assembly(None),
                AssemblyUpdate::Unknown => {}
            }
            assembly_view(engine)
        };
        let read = gameplay_frame(Some(assemble_state()), None);
        let failed = gameplay_frame(None, Some("assemble:choicesChanged"));
        for (step, frame) in [("读到", &read), ("读失败", &failed), ("再读到", &read)] {
            assert_eq!(feed(&mut engine, frame), Some(true), "{step}");
        }
        assert_eq!(
            feed(&mut engine, &gameplay_frame(None, None)),
            None,
            "读成功、界面已关：这次选择藏起来"
        );
    }

    /// 读取被禁用 / 断开 / 偏移存疑时撤掉内存拼装快照，但不把这次选择藏起来——发现面板
    /// 退回日志侧视图；之前因界面关闭藏起来的选择同样恢复成日志侧视图。
    #[test]
    fn losing_the_reader_falls_back_to_the_log_side_discover_view() {
        use super::{assembly_update, AssemblyUpdate};
        let mut engine = assembly_choice_engine();
        let shown = |engine: &mut crate::engine::Engine| {
            let t = engine.tracker();
            let AssemblyUpdate::Shown(state) = assembly_update(
                &gameplay_frame(Some(assemble_state()), None),
                true,
                t.match_started_at(),
                t.assembly_generation(),
            ) else {
                panic!("读到拼装");
            };
            engine.set_live_assembly(Some(state));
            assert_eq!(assembly_view(engine), Some(true), "拼装视图");
            let _ = engine.take_changed();
        };
        shown(&mut engine);
        engine.set_mem_reader(None, None);
        assert_eq!(assembly_view(&engine), Some(false), "读取停用：日志侧视图");
        assert!(engine.take_changed(), "视图变了要广播");

        shown(&mut engine);
        engine.set_mem_reader(
            Some(hm_contract::types::MemReaderVM {
                attached: true,
                offsets_suspect: Some(true),
                ..hm_contract::types::MemReaderVM::default()
            }),
            None,
        );
        assert_eq!(assembly_view(&engine), Some(false), "偏移存疑：日志侧视图");

        shown(&mut engine);
        engine.set_live_assembly(None);
        assert_eq!(assembly_view(&engine), None, "界面关了：藏起来");
        engine.set_mem_reader(None, None);
        assert_eq!(
            assembly_view(&engine),
            Some(false),
            "读取停用后不再认「界面关了」"
        );
    }

    /// 发现面板是否在、是否每张都是拼装视图。
    fn assembly_view(engine: &crate::engine::Engine) -> Option<bool> {
        engine
            .tracker()
            .discover_vm()
            .map(|d| d.cards.iter().all(|c| c.assemble_half.is_some()))
    }

    /// 本方第 3 回合、日志侧正在进行一次拼装发现（choice 7）的引擎。
    fn assembly_choice_engine() -> crate::engine::Engine {
        use hm_core::events::{DiscoverChoice, PowerEvent as E};
        let mut engine = crate::test_support::test_engine();
        let t = engine.tracker_mut();
        t.set_now(Box::new(|| AT));
        let start: Vec<E> = serde_json::from_str(
            r#"[{"type":"gameStart"},{"type":"localPlayer","playerId":1,"name":"A#1"},
                {"type":"turn","turn":3,"currentPlayerId":1}]"#,
        )
        .expect("开局事件");
        t.feed_power_events(&start, false, true);
        let choices = assemble_state()
            .choices
            .into_iter()
            .map(|c| DiscoverChoice {
                entity_id: i64::from(c.entity_id),
                card_id: c.card_id,
                ..Default::default()
            })
            .collect();
        t.feed_power_events(
            &[E::Discover {
                originating_card_id: None,
                originating_entity_id: None,
                choice_id: 7,
                player_id: Some(1),
                source_card_id: Some("TIME_037".into()),
                source_entity_id: Some(70),
                cards: choices,
            }],
            false,
            true,
        );
        engine
    }

    /// 拼装未命中单独限量，读中变化类归并成一种——界面动画期间交替出现的
    /// `assemble:changed` / `assemble:choicesChanged` 只记一行，也挤不掉段位 / 悬停的诊断。
    #[test]
    fn assembly_misses_have_their_own_log_budget() {
        use hm_contract::types::MemReaderVM;
        use hm_memory::Frame;
        let mut log = super::MemLog::default();
        let attach = || Some((42u32, "6000.3.11".to_string(), "6000.3".to_string()));
        let vm = MemReaderVM {
            attached: true,
            ..MemReaderVM::default()
        };
        let frame = |assemble: &str, net: Option<&str>| Frame {
            assemble_miss: Some(assemble.to_string()),
            net_miss: net.map(str::to_owned),
            ..Frame::attached(42)
        };
        let _ = log.note(&Frame::attached(42), &vm, attach(), false);
        let raced: Vec<String> = [
            "assemble:changed",
            "assemble:choicesChanged",
            "assemble:hover:changed",
            "assemble:changed",
        ]
        .iter()
        .flat_map(|m| log.note(&frame(m, None), &vm, attach(), false))
        .collect();
        assert_eq!(
            raced,
            vec!["[memory] 拼装界面读取未命中：assemble:changed".to_string()]
        );
        let mut assembly_lines = raced.len();
        for i in 0..20 {
            let code = ["assemble:identity", "assemble:budget"][i % 2];
            assembly_lines += log.note(&frame(code, None), &vm, attach(), false).len();
        }
        assert_eq!(assembly_lines, super::MISS_LOG_MAX as usize, "拼装单独限量");
        assert_eq!(
            log.note(
                &frame("assemble:budget", Some("valueSlots:n=3")),
                &vm,
                attach(),
                false
            ),
            vec!["[memory] 段位 / 战棋分未读全：valueSlots:n=3".to_string()],
            "段位诊断的额度没被拼装用掉"
        );
    }

    /// 偏移失配提示从首次成立起保持（侧车 `DiagState` 的锁存值），直到读到关键数据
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
            super::mem_reader_vm(&frame, diag.suspect()).offsets_suspect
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
            super::mem_reader_vm(&detached, diag.suspect()).offsets_suspect,
            None
        );
        // 未附着的帧不谈偏移失配（锁存值即便还没复位）
        assert_eq!(super::mem_reader_vm(&detached, true).offsets_suspect, None);
    }

    use super::{apply_window_frame, hs_window_scale_factor, refresh_hs_window_timestamp};
    use crate::policy::{hs_window_fingerprint, hs_window_to_vm};
    use hm_contract::types::ArenaMode;
    use hm_memory::protocol::{ArenaDecks, DeckSlot, DeckSlots, HsWindow, Rect};

    fn slots(tag: &str) -> DeckSlots {
        DeckSlots {
            slots: vec![DeckSlot {
                card_id: tag.to_string(),
                count: 2,
            }],
            ..DeckSlots::default()
        }
    }

    /// 偏移失配提示锁存期间（后续帧不再带 `diag`）读出的候选 / 商店 / 悬停卡同样不采信。
    #[test]
    fn latched_offsets_suspect_drops_untrusted_reads() {
        let s = |v: &[&str]| v.iter().map(|x| (*x).to_string()).collect::<Vec<_>>();
        let frame = hm_memory::Frame {
            attached: true,
            arena_draft: Some(hm_memory::protocol::ArenaDraft {
                choices: Some(s(&["Default", "m_actor", "CS2_029"])),
                underground_active: Some(false),
                ..Default::default()
            }),
            bg_shop: Some(s(&["Default", "m_minions"])),
            hover_card: Some("m_cardId".to_string()),
            ..hm_memory::Frame::default()
        };
        let vm = super::mem_reader_vm(&frame, true);
        assert_eq!(vm.offsets_suspect, Some(true));
        assert!(vm.bg_shop.is_none());
        assert!(vm.arena_choices.is_none());
        assert!(vm.arena_selection_mode.is_none());
        assert!(vm.hover_card_id.is_none());
        // 锁存放掉之后照常采信
        let vm = super::mem_reader_vm(&frame, false);
        assert_eq!(vm.arena_selection_mode, Some(ArenaMode::Normal));
        assert_eq!(vm.bg_shop.map(|v| v.len()), Some(2));
    }

    /// 偏移疑点期间（当帧 `diag` 或锁存）侧车牌集不交给引擎——进行中轮次的牌组与模式
    /// 都不被改写（`decks` 会整表替换牌组并落盘，`underground_active` 会回写模式）；疑点放掉后
    /// 可信读取照常写入。走生产那一串：`mem_reader_inputs` → `Engine::set_mem_reader` →
    /// `Engine::drain` → `drain::deliver_drain` → `ArenaStore`。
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
            let (vm, deck) = super::mem_reader_inputs(f, latched);
            assert_eq!(vm.offsets_suspect, Some(true), "夹具：疑点成立");
            assert!(deck.is_none(), "疑点期的侧车牌集不交给引擎");
            engine.set_mem_reader(Some(vm), deck);
            let drain = engine.drain();
            assert!(drain.memory_deck.is_none());
            let _ = crate::drain::deliver_drain(s, &drain);
        }
        assert!(
            run_state(s).1.is_empty(),
            "疑点期 ArenaStore 的牌组不被写入"
        );
        assert_eq!(run_mode(s), None, "疑点期不回写轮次模式");

        // 疑点放掉：可信读取照常写入（模式回写 + 牌组）
        let trusted = frame(slots("CS2_029"), false);
        let (vm, deck) = super::mem_reader_inputs(&trusted, false);
        assert_eq!(vm.offsets_suspect, None);
        assert!(deck.is_some());
        engine.set_mem_reader(Some(vm), deck);
        assert!(crate::drain::deliver_drain(s, &engine.drain()));
        assert_eq!(run_state(s).1, vec!["CS2_029x2".to_string()]);
        assert_eq!(run_mode(s), Some(ArenaMode::Normal));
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

    /// 窗口没变时每拍刷新 `updatedAt`（150 ms）会让热帧指纹每拍都变，广播去重在生产里
    /// 整个失效；按 5 s 取整后同一窗口内的连续采样指纹不变，而 15 s 的新鲜度判定仍然成立。
    #[test]
    fn unchanged_window_poll_stamp_is_bucketed() {
        let mut vm = Some(hm_contract::types::HsWindowVM {
            updated_at: 0,
            ..hm_contract::types::HsWindowVM::default()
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
        assert!(hm_domain::policy::hs_window_fresh(
            vm.as_ref(),
            25_010 + 9_000,
            hm_domain::policy::HS_WINDOW_STALE_MS
        ));
    }

    /// 跟窗一拍里窗口指纹变了要让调用方广播（状态页「请改无边框窗口」、对手手牌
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

    /// pid 被置 None 的那一拍（跟窗尚未采到 absent 的竞态，或进程快照单拍失败）清掉了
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
        let mut vm = Some(hm_contract::types::HsWindowVM {
            updated_at: 10,
            ..hm_contract::types::HsWindowVM::default()
        });
        refresh_hs_window_timestamp(&mut vm, 20_000);
        assert_eq!(vm.expect("cached window").updated_at, 20_000);

        let mut absent = None;
        refresh_hs_window_timestamp(&mut absent, 20_000);
        assert!(absent.is_none());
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

    #[cfg(not(windows))]
    #[test]
    fn linux_has_no_hearthstone_pid() {
        assert!(super::hearthstone_pid().is_none());
    }

    /// 真机缺陷 #10 / #14：内存读取诊断日志只在附着 / 断开 / 疑点 / 字段变化时写，同值不重复，悬停翻转限量。
    #[test]
    fn mem_log_writes_only_on_changes() {
        use hm_contract::types::MemReaderVM;
        use hm_memory::Frame;
        let mut log = super::MemLog::default();
        let attach = || Some((42u32, "6000.3.11".to_string(), "6000.3".to_string()));
        // 未附着、从未附着过：什么都不写
        assert!(log
            .note(&Frame::detached(None), &MemReaderVM::default(), None, false)
            .is_empty());

        let frame = Frame::attached(42);
        let vm = MemReaderVM {
            attached: true,
            scene: Some(3),
            ..MemReaderVM::default()
        };
        let lines = log.note(&frame, &vm, attach(), false);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert_eq!(
            lines[0],
            "[memory] 已附着炉石进程：pid=42，unity=6000.3.11，偏移表=6000.3"
        );
        assert_eq!(
            lines[1],
            "[memory] 帧字段变化：场景=3，段位=无，战棋分=无，Duo 分=无，悬停卡=无"
        );
        assert!(
            log.note(&frame, &vm, attach(), false).is_empty(),
            "同值不重复"
        );

        let ranked = MemReaderVM {
            rank: Some("狂野段5★3".to_string()),
            bg_rating: Some(6400),
            ..vm.clone()
        };
        let lines = log.note(&frame, &ranked, attach(), false);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(
            lines[0].contains("段位=狂野段5★3，战棋分=6400"),
            "{lines:?}"
        );

        // netMiss：出现记一次，同串不再记
        let mut missing = frame.clone();
        missing.net_miss = Some("valueSlots:n=3:types=A".to_string());
        assert_eq!(
            log.note(&missing, &ranked, attach(), false),
            vec!["[memory] 段位 / 战棋分未读全：valueSlots:n=3:types=A".to_string()]
        );
        assert!(log.note(&missing, &ranked, attach(), false).is_empty());

        // 悬停：帧里有且宿主采信 / 帧里有但宿主没采信，分开记
        let mut hovering = frame.clone();
        hovering.hover_card = Some("CORE_EX1_116".to_string());
        let hovered_vm = MemReaderVM {
            hover_card_id: Some("CORE_EX1_116".to_string()),
            ..ranked.clone()
        };
        assert_eq!(
            log.note(&hovering, &hovered_vm, attach(), false),
            vec!["[memory] 悬停卡：有（本次附着第 1 次变化）".to_string()]
        );
        let lines = log.note(&hovering, &ranked, attach(), false);
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert!(lines[0].contains("宿主未采信"), "{lines:?}");
        // 翻转限量：本次附着合计不超过上限
        let mut flips = 2;
        for i in 0..(super::HOVER_FLIP_LOG_MAX * 2) {
            let f = if i % 2 == 0 { &frame } else { &hovering };
            flips += log
                .note(f, &ranked, attach(), false)
                .iter()
                .filter(|l| l.starts_with("[memory] 悬停卡"))
                .count();
        }
        assert_eq!(flips, super::HOVER_FLIP_LOG_MAX as usize);

        // 疑点翻转与断开
        let lines = log.note(&hovering, &ranked, attach(), true);
        assert!(
            lines.iter().any(|l| l.starts_with("[memory] 偏移疑似失配")),
            "{lines:?}"
        );
        assert_eq!(
            log.note(&Frame::detached(None), &MemReaderVM::default(), None, false),
            vec!["[memory] 已断开炉石进程（未运行、权限不足或已退出）".to_string()]
        );
    }
}
