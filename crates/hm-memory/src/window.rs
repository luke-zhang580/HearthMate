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
    /// DwmGetWindowAttribute(DWMWA_CLOAKED) != 0，独占全屏的尽力特征
    pub cloaked: bool,
    /// 客户区（屏幕坐标、物理像素）
    pub client: Rect,
    /// 所在显示器的 rcMonitor
    pub monitor: Rect,
}

/// 协议 §3 的 mode 判定：
/// - 有标题栏 → windowed；
/// - 无标题栏且客户区铺满显示器 → borderless，若 DWM 报告被遮蔽则疑似独占全屏；
/// - 其余（含最小化时的无效矩形）判不出 → unknown。
pub fn decide_mode(f: &WindowFacts) -> WindowMode {
    if f.has_caption {
        return WindowMode::Windowed;
    }
    if f.minimized {
        // 最小化时 GetWindowRect 返回 (-32000,-32000)，拿它和显示器比毫无意义
        return WindowMode::Unknown;
    }
    if f.client == f.monitor && f.client.w > 0 && f.client.h > 0 {
        if f.cloaked {
            return WindowMode::Fullscreen;
        }
        return WindowMode::Borderless;
    }
    WindowMode::Unknown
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
        minimized: Some(facts.minimized),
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
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetForegroundWindow, GetWindowLongW, GetWindowRect,
        GetWindowThreadProcessId, IsIconic, IsWindowVisible, GWL_EXSTYLE, GWL_STYLE, WS_CAPTION,
        WS_EX_TOOLWINDOW,
    };

    /// 侧车进程一启动就声明 per-monitor v2，之后所有矩形都是物理像素（协议 §3）。
    pub fn init_dpi_awareness() {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
    }

    struct FindCtx {
        pid: u32,
        best: HWND,
        best_area: i64,
    }

    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = unsafe { &mut *(lparam as *mut FindCtx) };
        let mut pid: u32 = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        if pid != ctx.pid || unsafe { IsWindowVisible(hwnd) } == 0 {
            return TRUE;
        }
        // 工具窗 / 零尺寸窗不是主窗口（Unity 会建若干隐藏辅助窗）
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
        if unsafe { GetWindowRect(hwnd, &mut wr) } == 0 {
            return HsWindow::absent(ts);
        }
        let mut cr = RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        let client = if unsafe { GetClientRect(hwnd, &mut cr) } != 0 {
            let mut origin = POINT { x: 0, y: 0 };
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
        let hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if !hmon.is_null() {
            let mut mi: MONITORINFO = unsafe { std::mem::zeroed() };
            mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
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

        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let minimized = unsafe { IsIconic(hwnd) } != 0;
        let mut cloaked: u32 = 0;
        let cloaked = unsafe {
            DwmGetWindowAttribute(
                hwnd,
                DWMWA_CLOAKED as u32,
                &mut cloaked as *mut u32 as *mut c_void,
                std::mem::size_of::<u32>() as u32,
            )
        } == 0
            && cloaked != 0;

        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let mut fg_pid: u32 = 0;
        let fg = unsafe { GetForegroundWindow() };
        if !fg.is_null() {
            unsafe { GetWindowThreadProcessId(fg, &mut fg_pid) };
        }

        build_window(
            pid,
            hwnd_u,
            rect_of(wr),
            WindowFacts {
                has_caption: style & WS_CAPTION == WS_CAPTION,
                minimized,
                cloaked,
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
        let exclusive = WindowFacts {
            cloaked: true,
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
