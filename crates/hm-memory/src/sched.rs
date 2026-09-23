//! 采样调度与诊断计数。时间全部由调用方注入（`now_ms`），所以整段节奏逻辑在 host 上可测。
//!
//! 节奏（v1 + 协议 §3）：
//! - 完整帧：疑点 5 s > 选秀/悬停热态 200 ms > 附着且有关键数据 1 s > 默认 2 s；
//!   默认周期即协议要求的 2 s 心跳，所以非疑点态下永远至少每 2 s 一帧完整 v1 字段。
//!   疑点态保留 v1 的 5 s 退避（偏移不匹配时不值得每 2 s 全量扫一遍）。
//! - `hsWindow`：附着后每 150 ms 采样，仅在 present/frame/client/foreground/minimized/mode
//!   任一变化时发帧。

use crate::protocol::HsWindow;
use crate::window::SAMPLE_INTERVAL_MS;

pub const HEARTBEAT_MS: u64 = 2000;
pub const SUSPECT_MS: u64 = 5000;
pub const HOT_MS: u64 = 200;
pub const CRITICAL_MS: u64 = 1000;

/// 连续「attached 且已进入 Mono 解析、但关键读取全空」的轮询数阈值。
/// 普通轮询 2 s 一次，10 次 ≈ 20 s，足以跨过登录 / 场景加载期。
pub const CRITICAL_NULL_THRESHOLD: i32 = 10;

/// 完整帧周期（ms），对应 v1 `Program.PollTicks` ×100。
pub fn full_interval_ms(attached: bool, has_critical: bool, hot: bool, suspect: bool) -> u64 {
    if suspect {
        return SUSPECT_MS;
    }
    if attached && hot {
        return HOT_MS;
    }
    if attached && has_critical {
        return CRITICAL_MS;
    }
    HEARTBEAT_MS
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Plan {
    pub full: bool,
    pub window: bool,
}

pub struct Scheduler {
    full_due_at: u64,
    window_due_at: u64,
    prev_window: Option<HsWindow>,
}

impl Scheduler {
    pub fn new(now: u64) -> Self {
        Scheduler {
            full_due_at: now,
            window_due_at: now,
            prev_window: None,
        }
    }

    pub fn plan(&self, now: u64, attached: bool) -> Plan {
        Plan {
            full: now >= self.full_due_at,
            // 未附着时不采窗口：没有 pid 可查，按 v1 节奏走整帧就够
            window: attached && now >= self.window_due_at,
        }
    }

    pub fn note_full(
        &mut self,
        now: u64,
        attached: bool,
        has_critical: bool,
        hot: bool,
        suspect: bool,
    ) {
        self.full_due_at = now + full_interval_ms(attached, has_critical, hot, suspect);
    }

    /// 记一次窗口采样；返回是否需要发帧（变化才发）。
    pub fn note_window(&mut self, now: u64, w: &HsWindow) -> bool {
        self.window_due_at = now + SAMPLE_INTERVAL_MS;
        let changed = w.changed_from(self.prev_window.as_ref());
        self.prev_window = Some(w.clone());
        changed
    }

    /// 脱离进程时复位窗口基线，避免重新附着后第一帧被当成「没变化」而不发。
    pub fn reset_window(&mut self) {
        self.prev_window = None;
        self.window_due_at = 0;
    }

    #[cfg(test)]
    pub fn last_window(&self) -> Option<&HsWindow> {
        self.prev_window.as_ref()
    }

    /// 距下一次完整帧到期还有多久（ms；已到期为 0）。
    ///
    /// hm-app 的进程内读取线程不采窗口（跟窗是独立线程），按它切自己的睡眠片（IR-D-03）。
    pub fn full_wait_ms(&self, now: u64) -> u64 {
        self.full_due_at.saturating_sub(now)
    }

    /// 距下一个到期点的等待时长；上限 200 ms 以便及时响应 stdin 退出。
    pub fn sleep_ms(&self, now: u64, attached: bool) -> u64 {
        let mut next = self.full_due_at;
        if attached {
            next = next.min(self.window_due_at);
        }
        next.saturating_sub(now).clamp(10, 200)
    }
}

/// `offsets-suspect` 一次性诊断的计数器（v1 `Snapshot._criticalNullStreak` / `_diagSent`）。
#[derive(Default)]
pub struct DiagState {
    streak: i32,
    sent: bool,
}

impl DiagState {
    /// 本帧是否要附 diag；只发一次，直到任一关键读取恢复或进程脱离后复位。
    pub fn note(&mut self, has_critical: bool) -> bool {
        if has_critical {
            self.reset();
            return false;
        }
        self.streak += 1;
        if self.streak >= CRITICAL_NULL_THRESHOLD && !self.sent {
            self.sent = true;
            return true;
        }
        false
    }

    pub fn suspect(&self) -> bool {
        self.sent
    }

    pub fn reset(&mut self) {
        self.streak = 0;
        self.sent = false;
    }
}

/// 带最小间隔与次数上限的退避（A-03 选秀重扫 / 类表 30 s 重扫共用）。
pub struct Backoff {
    min_interval_ms: u64,
    max_count: u32,
    last_at: Option<u64>,
    count: u32,
}

impl Backoff {
    pub fn new(min_interval_ms: u64, max_count: u32) -> Self {
        Backoff {
            min_interval_ms,
            max_count,
            last_at: None,
            count: 0,
        }
    }

    pub fn allow(&mut self, now: u64) -> bool {
        if self.max_count > 0 && self.count >= self.max_count {
            return false;
        }
        if let Some(last) = self.last_at {
            if now.saturating_sub(last) < self.min_interval_ms {
                return false;
            }
        }
        self.last_at = Some(now);
        self.count += 1;
        true
    }

    /// 读到数据后清零次数（v1：命中即 `_draftRescanCount = 0`）。
    pub fn clear_count(&mut self) {
        self.count = 0;
    }

    #[cfg(test)]
    pub fn reset(&mut self) {
        self.last_at = None;
        self.count = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{HsWindow, Rect, WindowMode};

    #[test]
    fn full_interval_matches_v1_poll_ticks() {
        // v1 PollTicks：疑点 50 tick / 热态 2 / 有关键数据 10 / 默认 20（×100 ms）
        assert_eq!(full_interval_ms(true, true, true, true), 5000);
        assert_eq!(full_interval_ms(true, false, true, false), 200);
        assert_eq!(full_interval_ms(true, true, false, false), 1000);
        assert_eq!(full_interval_ms(true, false, false, false), 2000);
        assert_eq!(full_interval_ms(false, false, false, false), 2000);
        // 未附着时热态标志不该把周期拉到 200 ms
        assert_eq!(full_interval_ms(false, false, true, false), 2000);
    }

    #[test]
    fn non_suspect_cadence_always_satisfies_the_2s_heartbeat() {
        for attached in [true, false] {
            for critical in [true, false] {
                for hot in [true, false] {
                    assert!(
                        full_interval_ms(attached, critical, hot, false) <= HEARTBEAT_MS,
                        "attached={attached} critical={critical} hot={hot}"
                    );
                }
            }
        }
    }

    fn win(x: i32, fg: bool) -> HsWindow {
        HsWindow {
            present: true,
            pid: Some(1),
            hwnd: Some("0x1".into()),
            frame: Some(Rect {
                x,
                y: 0,
                w: 100,
                h: 100,
            }),
            client: Some(Rect {
                x,
                y: 0,
                w: 100,
                h: 100,
            }),
            monitor: None,
            dpi: Some(96),
            foreground: Some(fg),
            minimized: Some(false),
            mode: Some(WindowMode::Windowed),
            ts: x as u64,
        }
    }

    #[test]
    fn window_frames_only_on_change_at_150ms() {
        let mut s = Scheduler::new(1000);
        assert_eq!(
            s.plan(1000, true),
            Plan {
                full: true,
                window: true
            }
        );
        // 首帧总是变化（没有基线）
        assert!(s.note_window(1000, &win(0, true)));
        s.note_full(1000, true, true, false, false);
        // 150 ms 之内不采样
        assert_eq!(
            s.plan(1100, true),
            Plan {
                full: false,
                window: false
            }
        );
        assert_eq!(
            s.plan(1150, true),
            Plan {
                full: false,
                window: true
            }
        );
        // 同样的窗口不发帧
        assert!(!s.note_window(1150, &win(0, true)));
        // 位置变了才发
        assert!(s.note_window(1300, &win(20, true)));
        // 失焦也算变化
        assert!(s.note_window(1450, &win(20, false)));
        // 完整帧仍按 1 s（有关键数据）：1900 ms 时只有窗口采样到期
        assert_eq!(
            s.plan(1900, true),
            Plan {
                full: false,
                window: true
            }
        );
        assert_eq!(
            s.plan(2000, true),
            Plan {
                full: true,
                window: true
            }
        );
        // 未附着时不采窗口
        assert_eq!(
            s.plan(9999, false),
            Plan {
                full: true,
                window: false
            }
        );
    }

    #[test]
    fn window_baseline_resets_on_detach() {
        let mut s = Scheduler::new(0);
        assert!(s.note_window(0, &win(0, true)));
        assert!(!s.note_window(150, &win(0, true)));
        s.reset_window();
        assert!(s.last_window().is_none());
        assert!(s.note_window(300, &win(0, true)), "重新附着后第一帧必须发");
    }

    #[test]
    fn sleep_is_bounded() {
        let mut s = Scheduler::new(0);
        s.note_full(0, true, true, false, true); // 疑点：5 s 后才到期
        s.note_window(0, &win(0, true));
        // 附着时等到窗口采样点（150 ms），但单次等待不超过 200 ms
        assert_eq!(s.sleep_ms(0, true), 150);
        assert_eq!(s.sleep_ms(0, false), 200);
        assert_eq!(s.sleep_ms(4999, false), 10);
        assert_eq!(s.sleep_ms(99999, true), 10);
    }

    /// IR-D-03：进程内读取线程按「距完整帧到期」切睡眠片，周期与 `full_interval_ms` 一致。
    #[test]
    fn full_wait_counts_down_to_the_full_frame_due_time() {
        let mut s = Scheduler::new(0);
        assert_eq!(s.full_wait_ms(0), 0, "新起即到期");
        s.note_full(1_000, false, false, false, false);
        assert_eq!(s.full_wait_ms(1_000), HEARTBEAT_MS);
        assert_eq!(s.full_wait_ms(2_500), 500);
        assert_eq!(s.full_wait_ms(3_000), 0);
        assert_eq!(s.full_wait_ms(9_999), 0, "过期不下溢");
        s.note_full(3_000, true, false, false, true);
        assert_eq!(s.full_wait_ms(3_000), SUSPECT_MS);
    }

    #[test]
    fn diag_fires_once_after_ten_empty_polls() {
        let mut d = DiagState::default();
        for i in 0..CRITICAL_NULL_THRESHOLD - 1 {
            assert!(!d.note(false), "第 {i} 次不该报");
        }
        assert!(d.note(false), "第 10 次应报 offsets-suspect");
        assert!(d.suspect());
        assert!(!d.note(false), "只报一次");
        // 任一关键字段恢复即撤销
        assert!(!d.note(true));
        assert!(!d.suspect());
        for _ in 0..CRITICAL_NULL_THRESHOLD - 1 {
            assert!(!d.note(false));
        }
        assert!(d.note(false), "复位后可再报");
    }

    #[test]
    fn backoff_respects_interval_and_count() {
        let mut b = Backoff::new(5000, 3);
        assert!(b.allow(0));
        assert!(!b.allow(4999));
        assert!(b.allow(5000));
        assert!(b.allow(10_000));
        assert!(!b.allow(20_000), "次数上限 3 次");
        b.clear_count();
        assert!(b.allow(30_000));
        b.reset();
        assert!(b.allow(30_000), "reset 后间隔也一并清空");
        // 无次数上限的退避（类表 30 s 重扫）
        let mut c = Backoff::new(30_000, 0);
        assert!(c.allow(0));
        assert!(!c.allow(29_999));
        assert!(c.allow(30_000));
    }
}
