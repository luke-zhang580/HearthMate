//! 炉石窗口跟踪（协议 §3 的 `hsWindow`）。
//!
//! 判定与取值全部走下面这几个纯函数，Win32 部分只负责把 `GetWindowRect` / `GetClientRect` /
//! `GetMonitorInfoW` / `DwmGetWindowAttribute` 的原始结果喂进来——这样 mode 判定、矩形换算与
//! 范围校验在 Linux host 上也能测。进程启动时声明 PER_MONITOR_AWARE_V2，保证矩形是物理像素。

// 常量与纯函数由 Windows 实现与用例使用；host（无 Win32）构建下未被引用属正常。
#![cfg_attr(not(windows), allow(dead_code))]

use crate::protocol::{HsWindow, MonitorRect, Rect, WindowMode};

/// Node 端 `parseSidecarFrame` 的范围校验口径（协议 §4）；侧车先自查一遍，不把垃圾矩形发出去。
pub const COORD_LIMIT: i32 = 32768;
pub const SIZE_LIMIT: i32 = 16384;
pub const DPI_MIN: u32 = 48;
pub const DPI_MAX: u32 = 480;

/// 从 Win32 拿到的原始事实，mode 判定只依赖它。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowFacts {
    /// GetWindowLongW(GWL_STYLE) & WS_CAPTION
    pub has_caption: bool,
    /// IsIconic
    pub minimized: bool,
    /// DwmGetWindowAttribute(DWMWA_CLOAKED) != 0：窗口被 DWM 遮蔽（另一个虚拟桌面 / UWP 挂起 /
    /// Shell 隐藏），此刻用户看不见它
    pub cloaked: bool,
    /// 炉石在前台，且 `SHQueryUserNotificationState == QUNS_RUNNING_D3D_FULL_SCREEN`
    /// （Shell 报告有 D3D 独占全屏应用在跑，IR-D-28）
    pub d3d_fullscreen: bool,
    /// 客户区（屏幕坐标、物理像素）
    pub client: Rect,
    /// 所在显示器的 rcMonitor
    pub monitor: Rect,
}

/// 协议 §3 的 mode 判定：
/// - 有标题栏 → windowed；
/// - 无标题栏且客户区铺满显示器：Shell 报告 D3D 独占全屏（且炉石在前台）→ fullscreen，否则 borderless；
/// - 被 DWM 遮蔽（另一个虚拟桌面 / 挂起 / Shell 隐藏）→ unknown：此刻看不见，判不出；
/// - 其余（含最小化时的无效矩形）判不出 → unknown。
///
/// IR-D-28：旧判据把 `DWMWA_CLOAKED` 当独占全屏特征。按 DWM 文档 cloaked 与独占全屏无关：真正的
/// 独占全屏被判成 borderless（「请改无边框」的提示不出现），切到别的虚拟桌面的无边框炉石反被判成
/// fullscreen（状态页报 err）。
pub fn decide_mode(f: &WindowFacts) -> WindowMode {
    if f.has_caption {
        return WindowMode::Windowed;
    }
    if f.minimized {
        // 最小化时 GetWindowRect 返回 (-32000,-32000)，拿它和显示器比毫无意义
        return WindowMode::Unknown;
    }
    let covers_monitor = f.client == f.monitor && f.client.w > 0 && f.client.h > 0;
    if covers_monitor && f.d3d_fullscreen {
        return WindowMode::Fullscreen;
    }
    if f.cloaked {
        return WindowMode::Unknown;
    }
    if covers_monitor {
        return WindowMode::Borderless;
    }
    WindowMode::Unknown
}

/// 窗口此刻是否「看不见」：最小化，或被 DWM 遮蔽（另一个虚拟桌面 / 挂起 / Shell 隐藏，IR-D-28）。
/// 独占全屏以 Shell 的判定为准，不因遮蔽标记算作看不见。
fn hidden_from_user(f: &WindowFacts, mode: WindowMode) -> bool {
    f.minimized || (f.cloaked && mode != WindowMode::Fullscreen)
}

/// 客户区换算：GetClientRect 给的是 (0,0,w,h)，ClientToScreen 把左上角搬到屏幕坐标。
pub fn client_rect(client_wh: (i32, i32), screen_origin: (i32, i32)) -> Rect {
    Rect {
        x: screen_origin.0,
        y: screen_origin.1,
        w: client_wh.0,
        h: client_wh.1,
    }
}

pub fn rect_ok(r: &Rect) -> bool {
    r.x.abs() <= COORD_LIMIT
        && r.y.abs() <= COORD_LIMIT
        && r.w > 0
        && r.h > 0
        && r.w <= SIZE_LIMIT
        && r.h <= SIZE_LIMIT
}

pub fn monitor_ok(m: &MonitorRect) -> bool {
    rect_ok(&Rect {
        x: m.x,
        y: m.y,
        w: m.w,
        h: m.h,
    }) && rect_ok(&Rect {
        x: m.work_x,
        y: m.work_y,
        w: m.work_w,
        h: m.work_h,
    })
}

pub fn dpi_ok(dpi: u32) -> bool {
    (DPI_MIN..=DPI_MAX).contains(&dpi)
}

/// 组装上报对象；frame/client 不合法就整条判「没找到窗口」，宁可回落显示器逻辑也不发脏数据。
/// 最小化是例外：此时矩形本来就无意义，但 minimized 这个事实本身要送出去（悬浮层要隐藏）。
#[expect(
    clippy::too_many_arguments,
    reason = "协议 §3 hsWindow 的各字段逐个传入，便于与协议文档逐项对照"
)]
pub fn build_window(
    pid: u32,
    hwnd: u64,
    frame: Rect,
    facts: WindowFacts,
    monitor: Option<MonitorRect>,
    dpi: u32,
    foreground: bool,
    ts: u64,
) -> HsWindow {
    let mode = decide_mode(&facts);
    if !facts.minimized && (!rect_ok(&frame) || !rect_ok(&facts.client)) {
        return HsWindow::absent(ts);
    }
    HsWindow {
        present: true,
        pid: Some(pid),
        hwnd: Some(format!("0x{hwnd:08X}")),
        frame: if rect_ok(&frame) { Some(frame) } else { None },
        client: if rect_ok(&facts.client) {
            Some(facts.client)
        } else {
            None
        },
        monitor: monitor.filter(monitor_ok),
        dpi: if dpi_ok(dpi) { Some(dpi) } else { None },
        foreground: Some(foreground),
        // 被遮蔽按「看不见」上报（IR-D-28）：悬浮层随之收起，状态页不再误报独占全屏
        minimized: Some(hidden_from_user(&facts, mode)),
        mode: Some(mode),
        ts,
    }
}

/// hsWindow 采样间隔（协议 §3）。
pub const SAMPLE_INTERVAL_MS: u64 = 150;

/// 窗口跟踪器：按协议 §3 的节奏采样并做变化检测。
///
/// 侧车进程走 [`crate::sched::Scheduler`]（它还要和完整帧的节奏合并）；
/// **hm-app 的进程内跟窗线程**用这个更小的面：`poll` 只在
/// `present/frame/client/foreground/minimized/mode` 任一变化时返回 `Some`，
/// 没变就返回 `None`，调用方据此决定要不要 `set_bounds`。
#[derive(Debug, Default)]
pub struct WindowTracker {
    prev: Option<HsWindow>,
}

impl WindowTracker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 采一次；有变化返回新快照，无变化返回 `None`。`ts` 是 Unix 毫秒（协议 §3）。
    pub fn poll(&mut self, pid: u32, ts: u64) -> Option<HsWindow> {
        self.accept(sample(pid, ts))
    }

    /// 变化检测本身（采样已在别处完成时用；便于 host 上测）。
    pub fn accept(&mut self, w: HsWindow) -> Option<HsWindow> {
        let changed = w.changed_from(self.prev.as_ref());
        self.prev = Some(w.clone());
        changed.then_some(w)
    }

    /// 炉石退出 / 侧车重连：下一次 `poll` 必定视为变化。
    pub fn reset(&mut self) {
        self.prev = None;
    }

    #[must_use]
    pub fn last(&self) -> Option<&HsWindow> {
        self.prev.as_ref()
    }
}

#[cfg(windows)]
mod imp {
    use super::*;
    use std::ffi::c_void;
    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, POINT, RECT, TRUE};
    use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows_sys::Win32::Graphics::Gdi::{
        ClientToScreen, GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
    };
    use windows_sys::Win32::UI::HiDpi::{
        GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
    };
    use windows_sys::Win32::UI::Shell::{
        SHQueryUserNotificationState, QUERY_USER_NOTIFICATION_STATE, QUNS_RUNNING_D3D_FULL_SCREEN,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetForegroundWindow, GetWindowLongW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE, GWL_STYLE, WS_CAPTION,
        WS_EX_TOOLWINDOW,
    };

    /// 侧车进程一启动就声明 per-monitor v2，之后所有矩形都是物理像素（协议 §3）。
    pub fn init_dpi_awareness() {
        // SAFETY: 参数是系统定义的伪句柄常量，无指针入参；失败（已设过 / 清单里已声明）
        // 只返回 FALSE，不影响进程状态，这里不关心结果。
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    struct FindCtx {
        pid: u32,
        best: HWND,
        best_area: i64,
    }

    /// `EnumWindows` 的回调。
    ///
    /// # Safety
    ///
    /// 只能由 [`find_main_window`] 经 `EnumWindows` 调用：`lparam` 必须是指向存活 `FindCtx` 的指针，
    /// 且枚举期间没有别的引用指向它。
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY: lparam 是 find_main_window 栈上 FindCtx 的地址（见函数的 Safety 约定）；
        // EnumWindows 同步回调，枚举结束前该 FindCtx 一直存活且只在这里被访问。
        let ctx = unsafe { &mut *(lparam as *mut FindCtx) };
        let mut pid: u32 = 0;
        // SAFETY: hwnd 由系统枚举给出（窗口随时可能销毁，此时函数返回 0、pid 保持 0）；
        // `pid` 是栈上 u32，函数只写它。
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        // SAFETY: 只读窗口属性，无指针入参；无效句柄返回 0。
        if pid != ctx.pid || unsafe { IsWindowVisible(hwnd) } == 0 {
            return TRUE;
        }
        // 工具窗 / 零尺寸窗不是主窗口（Unity 会建若干隐藏辅助窗）
        // SAFETY: 只读窗口扩展样式，无指针入参；无效句柄返回 0。
        let ex_style = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        if ex_style & WS_EX_TOOLWINDOW != 0 {
            return TRUE;
        }
        let mut r = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `r` 是栈上 RECT，函数只写这 16 字节；无效句柄返回 0。
        if unsafe { GetWindowRect(hwnd, &mut r) } == 0 {
            return TRUE;
        }
        let area = (r.right - r.left).max(0) as i64 * (r.bottom - r.top).max(0) as i64;
        if area > ctx.best_area {
            ctx.best_area = area;
            ctx.best = hwnd;
        }
        TRUE
    }

    /// 找进程的顶层可见窗口（面积最大的那个即主窗）。
    pub fn find_main_window(pid: u32) -> Option<u64> {
        let mut ctx = FindCtx {
            pid,
            best: std::ptr::null_mut(),
            best_area: 0,
        };
        // SAFETY: 回调是本模块的 enum_proc，lparam 指向栈上的 `ctx`；EnumWindows 同步返回，
        // 回调只在这期间被调用，`ctx` 活过整个调用且期间没有别的引用（满足 enum_proc 的约定）。
        unsafe {
            EnumWindows(Some(enum_proc), &mut ctx as *mut FindCtx as LPARAM);
        }
        if ctx.best.is_null() || ctx.best_area <= 0 {
            None
        } else {
            Some(ctx.best as u64)
        }
    }

    fn rect_of(r: RECT) -> Rect {
        Rect::from_ltrb(r.left, r.top, r.right, r.bottom)
    }

    /// 采一帧窗口状态；找不到窗口返回 present=false。
    pub fn sample(pid: u32, ts: u64) -> HsWindow {
        let Some(hwnd_u) = find_main_window(pid) else {
            return HsWindow::absent(ts);
        };
        let hwnd = hwnd_u as HWND;
        let mut wr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `wr` 是栈上 RECT，函数只写它；窗口已销毁时返回 0，按「没有窗口」处理。
        if unsafe { GetWindowRect(hwnd, &mut wr) } == 0 {
            return HsWindow::absent(ts);
        }
        let mut cr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: `cr` 是栈上 RECT，函数只写它；失败返回 0 时回落窗口矩形。
        let client = if unsafe { GetClientRect(hwnd, &mut cr) } != 0 {
            let mut origin = POINT { x: 0, y: 0 };
            // SAFETY: `origin` 是栈上 POINT，函数原地改写这 8 字节。
            if unsafe { ClientToScreen(hwnd, &mut origin) } != 0 {
                client_rect(
                    (cr.right - cr.left, cr.bottom - cr.top),
                    (origin.x, origin.y),
                )
            } else {
                rect_of(wr)
            }
        } else {
            rect_of(wr)
        };

        let mut monitor: Option<MonitorRect> = None;
        let mut monitor_rect = Rect::default();
        // SAFETY: 无指针入参；DEFAULTTONEAREST 下只要窗口还在就返回一块显示器，失败为空句柄。
        let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if !hmon.is_null() {
            // SAFETY: MONITORINFO 是纯 POD（整数与 RECT），全零合法；cbSize 随即按文档填好。
            let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            // SAFETY: hmon 非空；`mi` 是栈上结构体且 cbSize 正确，函数只写这块内存。
            if unsafe { GetMonitorInfoW(hmon, &mut mi) } != 0 {
                let m = rect_of(mi.rcMonitor);
                let w = rect_of(mi.rcWork);
                monitor_rect = m;
                monitor = Some(MonitorRect {
                    x: m.x,
                    y: m.y,
                    w: m.w,
                    h: m.h,
                    work_x: w.x,
                    work_y: w.y,
                    work_w: w.w,
                    work_h: w.h,
                });
            }
        }

        // SAFETY: 只读窗口样式，无指针入参；窗口已销毁时返回 0。
        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        // SAFETY: 只读窗口状态，无指针入参。
        let minimized = unsafe { IsIconic(hwnd) } != 0;
        let mut cloaked: u32 = 0;
        // SAFETY: DWMWA_CLOAKED 的输出是一个 u32；传入栈上 `cloaked` 的地址与 size_of::<u32>()，
        // 函数最多写这 4 字节；失败时返回非 0 的 HRESULT，按「未隐身」处理。
        let cloaked = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                &mut cloaked as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>() as u32,
            )
        } == 0
            && cloaked != 0;

        // SAFETY: 只读窗口 DPI，无指针入参；无效句柄返回 0（dpi_ok 会拒掉）。
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let mut fg_pid: u32 = 0;
        // SAFETY: 无参数，只返回一个句柄值（可能为空）。
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_null() {
            // SAFETY: fg 非空；`fg_pid` 是栈上 u32，函数只写它。
            unsafe { GetWindowThreadProcessId(fg, &mut fg_pid) };
        }
        // 独占全屏的可靠特征（IR-D-28）：Shell 报告「D3D 全屏应用在跑」，且前台就是炉石。
        // DWMWA_CLOAKED 管的是虚拟桌面 / 挂起 / Shell 隐藏，与独占全屏无关
        let d3d_fullscreen = fg_pid == pid && {
            let mut state: QUERY_USER_NOTIFICATION_STATE = 0;
            // SAFETY: 出参是栈上 i32，函数只写这 4 字节、不保存指针；失败返回非 0 的 HRESULT，
            // 按「不是独占全屏」处理。
            let hr = unsafe { SHQueryUserNotificationState(&mut state) };
            hr == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN
        };

        build_window(
            pid,
            hwnd_u,
            rect_of(wr),
            WindowFacts {
                has_caption: style & WS_CAPTION == WS_CAPTION,
                minimized,
                cloaked,
                d3d_fullscreen,
                client,
                monitor: monitor_rect,
            },
            monitor,
            dpi,
            fg_pid == pid,
            ts,
        )
    }
}

#[cfg(not(windows))]
mod imp {
    use super::*;

    /// 非 Windows 占位：侧车照常运行并输出 present=false，便于在开发机上跑协议与调度。
    pub fn init_dpi_awareness() {}

    pub fn find_main_window(_pid: u32) -> Option<u64> {
        None
    }

    pub fn sample(_pid: u32, ts: u64) -> HsWindow {
        HsWindow::absent(ts)
    }
}

// find_main_window 只有 Windows 的 proc.rs 用；host 构建下允许未使用
#[cfg_attr(not(windows), allow(unused_imports))]
pub use imp::{find_main_window, init_dpi_awareness, sample};

#[cfg(test)]
mod tests {
    use super::*;

    fn r(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }

    #[test]
    fn mode_windowed_when_caption_present() {
        let f = WindowFacts {
            has_caption: true,
            client: r(100, 100, 1600, 900),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        assert_eq!(decide_mode(&f), WindowMode::Windowed);
        // 有标题栏且恰好铺满也仍是窗口化
        let full = WindowFacts {
            has_caption: true,
            client: r(0, 0, 2560, 1440),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        assert_eq!(decide_mode(&full), WindowMode::Windowed);
    }

    #[test]
    fn mode_borderless_and_fullscreen() {
        let borderless = WindowFacts {
            has_caption: false,
            client: r(0, 0, 2560, 1440),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        assert_eq!(decide_mode(&borderless), WindowMode::Borderless);
        // 独占全屏看 Shell 的 D3D 全屏判定（IR-D-28），不看 DWMWA_CLOAKED
        let exclusive = WindowFacts {
            d3d_fullscreen: true,
            ..borderless
        };
        assert_eq!(decide_mode(&exclusive), WindowMode::Fullscreen);
        // 副屏（负坐标）上的无边框同样要认出来
        let second = WindowFacts {
            has_caption: false,
            client: r(-1920, 0, 1920, 1080),
            monitor: r(-1920, 0, 1920, 1080),
            ..Default::default()
        };
        assert_eq!(decide_mode(&second), WindowMode::Borderless);
    }

    /// IR-D-28：`DWMWA_CLOAKED` 不是独占全屏的特征（它指虚拟桌面 / UWP 挂起 / Shell 隐藏）。
    /// 旧判据下真正的独占全屏（不遮蔽）被判成 borderless，「悬浮层画不上去，请改无边框」的提示
    /// 不出现；无边框炉石切到另一个虚拟桌面（被遮蔽）反被判成 fullscreen，状态页报 err。
    /// 修后：Shell 报告 D3D 独占全屏（且炉石在前台）才是 fullscreen；被遮蔽只算「看不见」——
    /// mode 判不出、minimized 报 true（悬浮层随之收起）。
    #[test]
    fn exclusive_fullscreen_is_not_judged_by_cloaking() {
        let borderless = WindowFacts {
            has_caption: false,
            client: r(0, 0, 2560, 1440),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        let exclusive = WindowFacts {
            d3d_fullscreen: true,
            ..borderless
        };
        assert_eq!(decide_mode(&exclusive), WindowMode::Fullscreen);
        let other_desktop = WindowFacts {
            cloaked: true,
            ..borderless
        };
        assert_eq!(decide_mode(&other_desktop), WindowMode::Unknown);
        let w = build_window(
            3,
            0x1,
            r(0, 0, 2560, 1440),
            other_desktop,
            None,
            96,
            false,
            1,
        );
        assert!(w.present);
        assert_eq!(w.minimized, Some(true), "被遮蔽 = 看不见，悬浮层要收起");
        assert_eq!(w.mode, Some(WindowMode::Unknown));
        // 两个特征同时出现时以 Shell 的独占全屏为准（遮蔽只作「看不见」处理）
        let both = WindowFacts {
            cloaked: true,
            ..exclusive
        };
        assert_eq!(decide_mode(&both), WindowMode::Fullscreen);
        let w = build_window(3, 0x1, r(0, 0, 2560, 1440), both, None, 96, true, 1);
        assert_eq!(w.minimized, Some(false));
    }

    #[test]
    fn mode_unknown_when_undecidable() {
        // 无标题栏但没铺满：可能是自绘边框窗口，判不出
        let odd = WindowFacts {
            has_caption: false,
            client: r(0, 0, 1280, 720),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        assert_eq!(decide_mode(&odd), WindowMode::Unknown);
        // 最小化：矩形是 (-32000,-32000)，不拿它做判定
        let min = WindowFacts {
            has_caption: false,
            minimized: true,
            client: r(-32000, -32000, 160, 28),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        assert_eq!(decide_mode(&min), WindowMode::Unknown);
    }

    #[test]
    fn client_rect_is_screen_anchored() {
        assert_eq!(client_rect((1600, 900), (108, 139)), r(108, 139, 1600, 900));
    }

    #[test]
    fn range_checks_match_node_side() {
        assert!(rect_ok(&r(0, 0, 2560, 1440)));
        assert!(rect_ok(&r(-1920, -1080, 1920, 1080)));
        assert!(!rect_ok(&r(0, 0, 0, 100)));
        assert!(!rect_ok(&r(0, 0, 20000, 100)));
        assert!(!rect_ok(&r(40000, 0, 100, 100)));
        assert!(dpi_ok(96) && dpi_ok(144) && dpi_ok(480));
        assert!(!dpi_ok(0) && !dpi_ok(47) && !dpi_ok(481));
        assert!(monitor_ok(&MonitorRect {
            x: 0,
            y: 0,
            w: 2560,
            h: 1440,
            work_x: 0,
            work_y: 0,
            work_w: 2560,
            work_h: 1392,
        }));
        assert!(!monitor_ok(&MonitorRect {
            x: 0,
            y: 0,
            w: 2560,
            h: 1440,
            work_x: 0,
            work_y: 0,
            work_w: 0,
            work_h: 0,
        }));
    }

    #[test]
    fn build_window_fails_closed_on_garbage_rects() {
        let facts = WindowFacts {
            has_caption: true,
            client: r(0, 0, 99999, 10),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        let w = build_window(1, 0xa0b2c, r(0, 0, 1600, 900), facts, None, 96, true, 5);
        assert!(!w.present);
        assert_eq!(w.ts, 5);
    }

    #[test]
    fn build_window_reports_minimized_without_rect_checks() {
        let facts = WindowFacts {
            has_caption: true,
            minimized: true,
            client: r(-32000, -32000, 160, 28),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        let w = build_window(
            42,
            0xa0b2c,
            r(-32000, -32000, 160, 28),
            facts,
            None,
            96,
            false,
            7,
        );
        assert!(w.present);
        assert_eq!(w.minimized, Some(true));
        assert_eq!(w.foreground, Some(false));
        // 最小化的窗口化模式仍是 windowed（标题栏判定在前），只是矩形不可信
        assert_eq!(w.mode, Some(WindowMode::Windowed));
        assert_eq!(w.hwnd.as_deref(), Some("0x000A0B2C"));
    }

    #[test]
    fn build_window_drops_out_of_range_dpi_only() {
        let facts = WindowFacts {
            has_caption: false,
            client: r(0, 0, 2560, 1440),
            monitor: r(0, 0, 2560, 1440),
            ..Default::default()
        };
        let w = build_window(9, 0x1, r(0, 0, 2560, 1440), facts, None, 0, true, 1);
        assert!(w.present);
        assert_eq!(w.dpi, None);
        assert_eq!(w.mode, Some(WindowMode::Borderless));
        assert_eq!(w.client, Some(r(0, 0, 2560, 1440)));
    }
}

#[cfg(test)]
mod tracker_tests {
    use super::WindowTracker;
    use crate::protocol::{HsWindow, Rect};

    #[test]
    fn tracker_emits_only_on_change() {
        let mut t = WindowTracker::new();
        let base = HsWindow::absent(1);
        assert!(t.accept(base.clone()).is_some(), "首帧必须视为变化");
        assert!(t.accept(base.clone()).is_none(), "无变化不该出帧");

        let mut moved = base.clone();
        moved.present = true;
        moved.client = Some(Rect {
            x: 0,
            y: 0,
            w: 800,
            h: 600,
        });
        assert!(t.accept(moved.clone()).is_some());
        assert!(t.accept(moved.clone()).is_none());

        // ts 只是时间戳，不进变化判据（否则每 150 ms 都会出帧）
        let mut later = moved.clone();
        later.ts = 999;
        assert!(t.accept(later).is_none(), "只有 ts 变不算变化");

        t.reset();
        assert!(t.last().is_none());
        assert!(t.accept(moved).is_some(), "reset 后首帧必须视为变化");
    }
}
