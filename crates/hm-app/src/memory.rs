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
//!   （M2：`updatedAt` 只在内容真变时推进，否则 `state` 指纹每帧变 → 广播风暴）；
//! - 随后刷新悬浮层几何与显隐。
//!
//! 内存读取那一半（卡牌 / 竞技场候选 / 段位）是 W2：`hm_memory::Reader` 已经就绪，
//! 但它要往 `hm_core::tracker` 里灌数据，而 tracker 本波次还是占位。
//!
//! # 待真机复验（Windows）
//!
//! - 采样需要炉石进程 pid：`hm_memory::proc` 的进程枚举只在 Windows 上有实现；
//! - DPI 换算：跟窗帧是物理像素，Tauri 用逻辑像素，按悬浮层所在显示器的 `scale_factor` 换；
//!   混合 DPI 多显示器下要在真机核对；
//! - 附着失败（权限 / 杀软）时按「读不到窗口」处理，悬浮层回落显示器工作区。

use tauri::{AppHandle, Manager as _};

use crate::context::AppContext;
use crate::policy;

/// 起跟窗采样线程。`memoryReaderEnabled` 关掉时线程照常在，只是每拍什么都不做
/// ——这样用户在设置页来回扳开关不会反复起线程。
pub fn spawn_window_tracker(app: &AppHandle) {
    let handle = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut tracker = hm_memory::WindowTracker::new();
        let mut pid: Option<u32> = None;
        let mut tick: u64 = 0;
        let mut ticker =
            tokio::time::interval(std::time::Duration::from_millis(policy::HS_WINDOW_POLL_MS));
        loop {
            ticker.tick().await;
            let Some(ctx) = handle.try_state::<AppContext>() else {
                continue;
            };
            let (quitting, enabled) =
                ctx.with(|c| (c.is_quitting, c.settings.flag("memoryReaderEnabled")));
            if quitting {
                return;
            }
            if !enabled {
                // 关掉时把上一帧清掉：否则悬浮层会一直贴在一个不再更新的矩形上
                let had = ctx.with(|c| {
                    let had = c.hs_window.is_some();
                    c.hs_window = None;
                    c.hs_window_vm = None;
                    c.hs_window_key = "\u{0}".to_string();
                    had
                });
                if had {
                    tracker.reset();
                    crate::overlay::update_overlay_visibility(&handle);
                }
                continue;
            }
            // pid 解析比跟窗贵得多（进程快照 + 模块扫描），按 PID_RESOLVE_EVERY 拍一次
            tick = tick.wrapping_add(1);
            if pid.is_none() || tick % PID_RESOLVE_EVERY == 0 {
                pid = hearthstone_pid();
            }
            let Some(pid) = pid else {
                // 炉石没在跑：与上面同理，清掉上一帧
                let had = ctx.with(|c| {
                    let had = c.hs_window.is_some();
                    c.hs_window = None;
                    c.hs_window_vm = None;
                    had
                });
                if had {
                    tracker.reset();
                    crate::overlay::update_overlay_visibility(&handle);
                }
                continue;
            };
            let now = crate::logging::now_ms();
            let ts = u64::try_from(now).unwrap_or(0);
            let Some(frame) = tracker.poll(pid, ts) else {
                // 没变化：什么都不用做（这正是 WindowTracker 存在的意义）
                continue;
            };
            let scale = overlay_scale_factor(&handle);
            ctx.with(|c| {
                let key = policy::hs_window_fingerprint(Some(&frame));
                if key != c.hs_window_key {
                    c.hs_window_key = key;
                    c.hs_window_vm = policy::hs_window_to_vm(
                        Some(&frame),
                        |r| hm_core::types::DipRect {
                            x: r.x / scale,
                            y: r.y / scale,
                            width: r.width / scale,
                            height: r.height / scale,
                        },
                        now,
                    );
                }
                c.hs_window = Some(frame);
            });
            crate::overlay::update_overlay_visibility(&handle);
        }
    });
}

/// 悬浮层所在显示器的缩放系数（物理 → 逻辑）。读不到按 1.0。
fn overlay_scale_factor(app: &AppHandle) -> f64 {
    crate::windows::overlay_window(app)
        .or_else(|| crate::windows::main_window(app))
        .and_then(|w| w.scale_factor().ok())
        .filter(|s| *s > 0.0)
        .unwrap_or(1.0)
}

/// 每隔多少拍重解析一次 pid（150 ms × 13 ≈ 2 s）。
const PID_RESOLVE_EVERY: u64 = 13;

/// 炉石进程 pid。
///
/// 走 [`hm_memory::proc::find_hearthstone`]：它连「进程在但 mono 还没加载」
/// （闪屏期）都会给出 pid，而跟窗只要 pid 就够了。
#[cfg(windows)]
fn hearthstone_pid() -> Option<u32> {
    match hm_memory::proc::find_hearthstone() {
        hm_memory::proc::FindOutcome::Attached(a) => Some(a.pid),
        hm_memory::proc::FindOutcome::ProcessOnly(pid) => Some(pid),
        hm_memory::proc::FindOutcome::NotRunning => None,
    }
}

/// Linux 占位：返回「找不到」而非 panic（规格 §2.4）。
#[cfg(not(windows))]
fn hearthstone_pid() -> Option<u32> {
    None
}

/// `memoryReaderEnabled` 改动时的钩子（TS `syncMemoryReader`）。
///
/// 采样线程自己每拍读设置，所以这里只需要在**关掉**时立刻刷新一次悬浮层，
/// 不必等下一个 150 ms。
pub fn sync_memory_reader(app: &AppHandle) {
    crate::overlay::update_overlay_visibility(app);
}

#[cfg(test)]
mod tests {
    use crate::policy::{hs_window_fingerprint, hs_window_to_vm};
    use hm_memory::protocol::{HsWindow, Rect};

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

    #[cfg(not(windows))]
    #[test]
    fn linux_has_no_hearthstone_pid() {
        assert!(super::hearthstone_pid().is_none());
    }
}
