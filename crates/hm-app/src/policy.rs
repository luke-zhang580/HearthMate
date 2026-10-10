//! 悬浮层 / 剪贴板 / 窗口恢复的纯策略：本体已下沉到 [`hm_domain::policy`]（WP-2C W1 / P1-1，
//! 外审 A1 / A2），这里是垫片——`pub use hm_domain::policy::*;` 让 `crate::policy::…` 调用路径不变。
//!
//! 留在 hm-app 的只有吃 `hm_memory::protocol::HsWindow` 原始快照的几个函数（hm-domain 不依赖 hm-memory）：
//! [`hs_window_fingerprint`]（TS `hsWindowFingerprint`）、[`hs_window_to_vm`]（TS `hsWindowToVM`）及其两个
//! 私有换算，以及 [`overlay_placement`]——它把原始快照的客户区转成 [`PhysicalClient`] 后交给
//! [`overlay_placement_for_client`]。与 `ipc::validate` 对拍的契约用例也留在这里（要用 hm-app 的校验器）。

pub use hm_domain::policy::*;

use hm_core::types::{DipRect, HsWindowMode, HsWindowVM};
use hm_memory::protocol::{HsWindow, WindowMode};

/* ───────────────────────────── 跟窗（原始快照） ───────────────────────────── */

/// 内容指纹（TS `hsWindowFingerprint`）。
///
/// 跟窗帧带自增 `ts`，直接比对对象会让 `updatedAt` 每帧变化 → `state` 指纹每帧变 → 广播风暴。
/// 只把真正影响显隐与几何的字段入纹。
#[must_use]
pub fn hs_window_fingerprint(raw: Option<&HsWindow>) -> String {
    let Some(raw) = raw else { return String::new() };
    if !raw.present {
        return "absent".to_string();
    }
    let client = raw
        .client
        .map_or_else(String::new, |c| format!("{},{},{},{}", c.x, c.y, c.w, c.h));
    let monitor = raw.monitor.map_or_else(String::new, |m| {
        format!("{},{},{},{}", m.work_x, m.work_y, m.work_w, m.work_h)
    });
    let fg = match raw.foreground {
        None => "?",
        Some(true) => "fg",
        Some(false) => "bg",
    };
    let min = match raw.minimized {
        None => "?",
        Some(true) => "min",
        Some(false) => "norm",
    };
    let mode = raw.mode.map_or("?", window_mode_str);
    let dpi = raw.dpi.map_or_else(|| "?".to_string(), |d| d.to_string());
    format!("{client}|{monitor}|{fg}|{min}|{mode}|{dpi}")
}

fn window_mode_str(m: WindowMode) -> &'static str {
    match m {
        WindowMode::Windowed => "windowed",
        WindowMode::Borderless => "borderless",
        WindowMode::Fullscreen => "fullscreen",
        WindowMode::Unknown => "unknown",
    }
}

fn window_mode_vm(m: WindowMode) -> HsWindowMode {
    match m {
        WindowMode::Windowed => HsWindowMode::Windowed,
        WindowMode::Borderless => HsWindowMode::Borderless,
        WindowMode::Fullscreen => HsWindowMode::Fullscreen,
        WindowMode::Unknown => HsWindowMode::Unknown,
    }
}

/// 跟窗快照（物理像素）→ `AppState.hs.hsWindow`（DIP）（TS `hsWindowToVM`）。
///
/// `to_dip` 由调用方注入（Windows 上是 `scale_factor` 换算，非 Windows 与测试用恒等），
/// 本函数因此不依赖窗口系统，可直接单测。
#[must_use]
pub fn hs_window_to_vm(
    raw: Option<&HsWindow>,
    to_dip: impl Fn(DipRect) -> DipRect,
    now: i64,
) -> Option<HsWindowVM> {
    let raw = raw?;
    if !raw.present {
        return None;
    }
    let c = raw.client?;
    if c.w <= 0 || c.h <= 0 {
        return None;
    }
    let mut vm = HsWindowVM {
        client: to_dip(DipRect {
            x: f64::from(c.x),
            y: f64::from(c.y),
            width: f64::from(c.w),
            height: f64::from(c.h),
        }),
        updated_at: now,
        ..HsWindowVM::default()
    };
    if let Some(m) = raw.monitor {
        vm.monitor_work = Some(to_dip(DipRect {
            x: f64::from(m.work_x),
            y: f64::from(m.work_y),
            width: f64::from(m.work_w),
            height: f64::from(m.work_h),
        }));
    }
    vm.foreground = raw.foreground;
    vm.minimized = raw.minimized;
    vm.mode = raw.mode.map(window_mode_vm);
    vm.dpi = raw.dpi.map(i64::from);
    Some(vm)
}

/// 跟窗目标（IR-D-23）：从同一帧的原始快照取炉石客户区（`present=false` 或无客户区为 `None`），
/// 交给 [`overlay_placement_for_client`] 判定——能跟窗时下发客户区的**物理**像素，否则回落工作区（逻辑像素）。
#[must_use]
pub fn overlay_placement(
    hs_window: Option<&HsWindowVM>,
    hs_raw: Option<&HsWindow>,
    fallback_work_area: &DipRect,
    now: i64,
) -> OverlayPlacement {
    let client = hs_raw
        .filter(|r| r.present)
        .and_then(|r| r.client)
        .map(|c| PhysicalClient {
            x: c.x,
            y: c.y,
            w: c.w,
            h: c.h,
        });
    overlay_placement_for_client(hs_window, client, fallback_work_area, now)
}

#[cfg(test)]
mod tests {
    use super::{
        hs_window_fingerprint, hs_window_to_vm, InteractiveRect, OverlayHotkeyAction,
        OverlayHotkeyPayload, EXTRA_PANELS, OVERLAY_HOTKEY_BINDINGS,
    };
    use hm_core::types::DipRect;
    use hm_memory::protocol::{HsWindow, MonitorRect, Rect, WindowMode};

    fn rect(x: f64, y: f64, width: f64, height: f64) -> DipRect {
        DipRect {
            x,
            y,
            width,
            height,
        }
    }

    fn sample_window() -> HsWindow {
        HsWindow {
            present: true,
            client: Some(Rect {
                x: 10,
                y: 20,
                w: 1600,
                h: 900,
            }),
            monitor: Some(MonitorRect {
                x: 0,
                y: 0,
                w: 1920,
                h: 1080,
                work_x: 0,
                work_y: 0,
                work_w: 1920,
                work_h: 1040,
            }),
            foreground: Some(true),
            minimized: Some(false),
            mode: Some(WindowMode::Borderless),
            dpi: Some(96),
            ts: 1,
            ..HsWindow::default()
        }
    }

    #[test]
    fn fingerprint_ignores_ts_but_tracks_geometry() {
        let mut a = sample_window();
        let fp = hs_window_fingerprint(Some(&a));
        a.ts = 999;
        assert_eq!(hs_window_fingerprint(Some(&a)), fp, "ts 不入纹");
        a.client = Some(Rect {
            x: 11,
            y: 20,
            w: 1600,
            h: 900,
        });
        assert_ne!(hs_window_fingerprint(Some(&a)), fp, "客户区入纹");
        assert_eq!(hs_window_fingerprint(None), "");
        assert_eq!(hs_window_fingerprint(Some(&HsWindow::absent(3))), "absent");
        // 未知字段是 `?`，不是 false
        let unknown = HsWindow {
            present: true,
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            }),
            ts: 1,
            ..HsWindow::default()
        };
        assert!(hs_window_fingerprint(Some(&unknown)).contains("|?|?|?|?"));
    }

    #[test]
    fn to_vm_converts_and_drops_invalid() {
        let vm = hs_window_to_vm(Some(&sample_window()), |r| r, 7).expect("有快照");
        assert_eq!(vm.client.width, 1600.0);
        assert_eq!(vm.monitor_work.expect("工作区").height, 1040.0);
        assert_eq!(vm.updated_at, 7);
        assert_eq!(vm.dpi, Some(96));
        // present=false / 客户区为零都拿不到 VM
        assert!(hs_window_to_vm(Some(&HsWindow::absent(1)), |r| r, 7).is_none());
        let zero = HsWindow {
            present: true,
            client: Some(Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            }),
            ts: 1,
            ..HsWindow::default()
        };
        assert!(hs_window_to_vm(Some(&zero), |r| r, 7).is_none());
        assert!(hs_window_to_vm(None, |r| r, 7).is_none());
        // to_dip 注入：按 scale 2 缩一半
        let scaled = hs_window_to_vm(
            Some(&sample_window()),
            |r| DipRect {
                x: r.x / 2.0,
                y: r.y / 2.0,
                width: r.width / 2.0,
                height: r.height / 2.0,
            },
            7,
        )
        .expect("有快照");
        assert_eq!(scaled.client.width, 800.0);
    }

    /// IR-D-23：跟窗目标按炉石窗口的 DPI 从物理换成逻辑，tao 却按悬浮层**当前所在屏**的缩放换回
    /// 物理。笔记本 150% 屏 + 外接 100% 屏、炉石开在外接屏（客户区物理 (2880,0,1920,1080)、DPI 96）、
    /// 悬浮层此刻还在 150% 屏上：旧口径首次贴窗落到 (4320,0,2880,1620)，之后几何缓存按同一换算判
    /// 「已相等」不再下发。修后直接下发炉石客户区的物理像素，与悬浮层在哪块屏无关。
    #[test]
    fn overlay_follows_the_hs_client_in_physical_pixels_across_dpi() {
        use super::{overlay_placement, OverlayPlacement};
        let raw = HsWindow {
            present: true,
            client: Some(Rect {
                x: 2880,
                y: 0,
                w: 1920,
                h: 1080,
            }),
            dpi: Some(96),
            ts: 1,
            ..HsWindow::default()
        };
        // 跟窗线程按炉石 DPI（96 → 1.0）换成 DIP
        let vm = hs_window_to_vm(Some(&raw), |r| r, 1_000).expect("VM");
        let fallback = rect(0.0, 0.0, 1280.0, 680.0);
        let placement = overlay_placement(Some(&vm), Some(&raw), &fallback, 1_100);
        let overlay_scale = 1.5; // 悬浮层此刻所在的笔记本屏
        assert_eq!(
            placement.physical_bounds(overlay_scale),
            (2880, 0, 1920, 1080),
            "悬浮层要落在炉石客户区上，不随自己所在屏的缩放偏移"
        );
        assert!(matches!(placement, OverlayPlacement::Physical { .. }));
        // 150% 的炉石屏（DPI 144）：DIP 是物理 / 1.5，下发的仍是原始物理像素
        let hidpi = HsWindow {
            dpi: Some(144),
            ..raw.clone()
        };
        let vm = hs_window_to_vm(
            Some(&hidpi),
            |r| rect(r.x / 1.5, r.y / 1.5, r.width / 1.5, r.height / 1.5),
            1_000,
        )
        .expect("VM");
        let placement = overlay_placement(Some(&vm), Some(&hidpi), &fallback, 1_100);
        assert_eq!(placement.physical_bounds(1.0), (2880, 0, 1920, 1080));
        match placement {
            OverlayPlacement::Physical { scale, .. } => assert!((scale - 1.5).abs() < 1e-9),
            OverlayPlacement::Logical(_) => panic!("跟窗时应下发物理像素"),
        }
        // 跟不上（快照过期）：回落工作区，仍按逻辑坐标（悬浮层所在屏换算）
        let stale = overlay_placement(Some(&vm), Some(&hidpi), &fallback, 1_000 + 15_000);
        assert_eq!(stale, OverlayPlacement::Logical(fallback.clone()));
        assert_eq!(stale.physical_bounds(1.5), (0, 0, 1920, 1020));
        assert_eq!(
            overlay_placement(None, None, &fallback, 1),
            OverlayPlacement::Logical(fallback)
        );
    }

    /// w4-shell（r14）：`hm_contract::overlay` 给 WASM 悬浮层的同形类型（`OverlayHotkeyPayload` / `OverlayRectVM` /
    /// `OverlayIgnoreRequest`）与本模块 / `ipc::validate` 的口径逐字节相同：两份类型对同一组值序列化相等，契约那份序列化出的
    /// `overlay-set-ignore` 入参经宿主校验器解回同一组矩形。
    #[test]
    fn contract_overlay_payloads_match_policy_types() {
        use hm_core::overlay_vm as contract;

        let actions = [
            (
                OverlayHotkeyAction::ToggleLock,
                contract::OverlayHotkeyAction::ToggleLock,
            ),
            (
                OverlayHotkeyAction::TogglePanel,
                contract::OverlayHotkeyAction::TogglePanel,
            ),
            (
                OverlayHotkeyAction::NextDeck,
                contract::OverlayHotkeyAction::NextDeck,
            ),
        ];
        for (ours, theirs) in actions {
            assert_eq!(
                serde_json::to_string(&ours).expect("序列化"),
                serde_json::to_string(&theirs).expect("序列化")
            );
        }
        for (key, payload) in OVERLAY_HOTKEY_BINDINGS {
            let wire = serde_json::to_string(&payload).expect("序列化");
            let theirs: contract::OverlayHotkeyPayload =
                serde_json::from_str(&wire).expect("契约类型解得出宿主载荷");
            assert_eq!(
                serde_json::to_string(&theirs).expect("序列化"),
                wire,
                "{key}"
            );
            let back: OverlayHotkeyPayload = serde_json::from_str(&wire).expect("往返");
            assert_eq!(back, payload, "{key}");
        }
        for panel in EXTRA_PANELS {
            let ours = OverlayHotkeyPayload {
                action: OverlayHotkeyAction::TogglePanel,
                panel: Some(panel),
            };
            let name = serde_json::to_value(panel).expect("序列化");
            let theirs = contract::OverlayHotkeyPayload {
                action: contract::OverlayHotkeyAction::TogglePanel,
                panel: name.as_str().map(str::to_owned),
            };
            assert_eq!(
                serde_json::to_string(&ours).expect("序列化"),
                serde_json::to_string(&theirs).expect("序列化")
            );
        }

        let rects = [
            (
                InteractiveRect {
                    x: 12.0,
                    y: 40.0,
                    w: 280.0,
                    h: 512.0,
                },
                contract::OverlayRectVM {
                    x: 12.0,
                    y: 40.0,
                    w: 280.0,
                    h: 512.0,
                },
            ),
            (
                InteractiveRect {
                    x: -3.5,
                    y: 0.25,
                    w: 1.0,
                    h: 2.0,
                },
                contract::OverlayRectVM {
                    x: -3.5,
                    y: 0.25,
                    w: 1.0,
                    h: 2.0,
                },
            ),
        ];
        for (ours, theirs) in rects {
            assert_eq!(
                serde_json::to_string(&ours).expect("序列化"),
                serde_json::to_string(&theirs).expect("序列化")
            );
        }
        let req = contract::OverlayIgnoreRequest {
            ignore: true,
            rects: rects.iter().map(|(_, c)| *c).collect(),
        };
        let wire = serde_json::to_value(&req).expect("序列化");
        assert!(crate::ipc::validate::parse_overlay_ignore(
            wire.get("ignore")
        ));
        assert_eq!(
            crate::ipc::validate::parse_overlay_rects(wire.get("rects")),
            rects.iter().map(|(r, _)| *r).collect::<Vec<_>>()
        );
    }
}
