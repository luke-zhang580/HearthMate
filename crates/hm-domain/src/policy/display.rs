//! 显示器：签名、增删 / 缩放的监视，以及按重叠面积与距离挑选窗口所在的显示器。

use super::*;

/* ───────────────────────── 显示器增删 / 缩放 ───────────────────────── */

/// 一台显示器的几何指纹：物理位置 / 尺寸、工作区、缩放（缩放按位存，便于 `Eq`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct DisplaySig {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub work_x: i32,
    pub work_y: i32,
    pub work_width: u32,
    pub work_height: u32,
    pub scale_bits: u64,
}

impl DisplaySig {
    /// 这块屏的缩放（读不懂 / 非正数按 1.0）。
    #[must_use]
    pub fn scale(&self) -> f64 {
        let s = f64::from_bits(self.scale_bits);
        if s.is_finite() && s > 0.0 {
            s
        } else {
            1.0
        }
    }

    /// 物理外框（`DipRect` 只当 f64 矩形用，单位是物理像素）。
    #[must_use]
    pub fn physical_bounds(&self) -> DipRect {
        DipRect {
            x: f64::from(self.x),
            y: f64::from(self.y),
            width: f64::from(self.width),
            height: f64::from(self.height),
        }
    }

    /// 按这块屏自己的缩放换成逻辑几何（与 [`MonitorArea`] 同口径：物理 / scale）。
    #[must_use]
    pub fn monitor_area(&self) -> MonitorArea {
        let s = self.scale();
        let dip = |x: i32, y: i32, w: u32, h: u32| DipRect {
            x: f64::from(x) / s,
            y: f64::from(y) / s,
            width: f64::from(w) / s,
            height: f64::from(h) / s,
        };
        MonitorArea {
            bounds: dip(self.x, self.y, self.width, self.height),
            work: dip(self.work_x, self.work_y, self.work_width, self.work_height),
        }
    }
}

impl DisplayWatch {
    /// 记一次采样；与上一次不同（且不是第一次）返回 `true` = 该重排窗口。
    /// 顺序无关（枚举顺序可能随驱动变）；空采样（读不到显示器）不算变化、也不覆盖上一次。
    pub fn observe(&mut self, mut next: Vec<DisplaySig>) -> bool {
        if next.is_empty() {
            return false;
        }
        next.sort_unstable();
        match self.last.replace(next) {
            Some(prev) => self.last.as_ref() != Some(&prev),
            None => false,
        }
    }
}

/// 一台显示器的逻辑几何：整屏与工作区，都按**该屏自己的**缩放换算（物理 / scale）。
///
/// 与面板几何的换算口径一致：hm-app `windows` 存面板位置时用的是窗口所在屏的缩放，
/// tao 建窗时也按「逻辑坐标 × 某屏缩放落在该屏内」挑**枚举顺序第一块**屏。混合 DPI 下不同屏的
/// 逻辑矩形会互相重叠（低 DPI 主屏 + 高 DPI 副屏时，副屏左段的逻辑坐标同时落在主屏里），光凭逻辑
/// 坐标分不清是哪块屏、重叠相等时两边都取靠前的主屏。所以面板另存物理左上角并按物理
/// 像素复位（`windows::resolve_extra_panel_placement`），按逻辑矩形匹配只是没有物理坐标的旧数据的回落。
#[derive(Debug, Clone, PartialEq)]
pub struct MonitorArea {
    pub bounds: DipRect,
    pub work: DipRect,
}

/// 两个矩形的重叠面积（不重叠为 0）。
pub fn overlap_area(a: &DipRect, b: &DipRect) -> f64 {
    let w = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let h = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if w > 0.0 && h > 0.0 {
        w * h
    } else {
        0.0
    }
}

/// 两个矩形之间空隙的平方距离（相交 / 相接为 0）。
pub fn gap_distance_sq(a: &DipRect, b: &DipRect) -> f64 {
    let dx = (b.x - (a.x + a.width)).max(a.x - (b.x + b.width)).max(0.0);
    let dy = (b.y - (a.y + a.height))
        .max(a.y - (b.y + b.height))
        .max(0.0);
    dx * dx + dy * dy
}

/// 矩形落在哪块显示器上（判据同 Windows 的 `MonitorFromRect(MONITOR_DEFAULTTONEAREST)`）：
/// 重叠面积最大者；与任何屏都不重叠（副屏拔掉、坐标漂出去）取空隙最近者；
/// 同分取枚举顺序靠前的。没有显示器返回 `None`（调用方回落主屏）。
#[must_use]
pub fn display_matching(rect: &DipRect, monitors: &[MonitorArea]) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for (i, m) in monitors.iter().enumerate() {
        let area = overlap_area(rect, &m.bounds);
        if area > 0.0 && best.is_none_or(|(_, a)| area > a) {
            best = Some((i, area));
        }
    }
    if let Some((i, _)) = best {
        return Some(i);
    }
    let mut nearest: Option<(usize, f64)> = None;
    for (i, m) in monitors.iter().enumerate() {
        let d = gap_distance_sq(rect, &m.bounds);
        if nearest.is_none_or(|(_, n)| d < n) {
            nearest = Some((i, d));
        }
    }
    nearest.map(|(i, _)| i)
}
