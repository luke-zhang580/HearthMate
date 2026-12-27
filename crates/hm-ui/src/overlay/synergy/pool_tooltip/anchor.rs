//! 池浮层的面板镜像锚定与可视区避让计算。

use web_sys::Element;

use crate::overlay::geometry::Rect;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum AnchorSide {
    #[default]
    Right,
    Left,
    Below,
}

impl AnchorSide {
    pub(super) const fn as_str(self) -> &'static str {
        match self {
            Self::Right => "right",
            Self::Left => "left",
            Self::Below => "below",
        }
    }
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct AnchorPlacement {
    pub(super) left: String,
    pub(super) right: String,
    pub(super) top: String,
    pub(super) bottom: String,
    pub(super) width: String,
    pub(super) height: String,
    pub(super) side: AnchorSide,
}

fn parse_px(s: &str) -> Option<f64> {
    let num = s.strip_suffix("px")?;
    let v = js_sys::parse_float(num);
    v.is_finite().then_some(v)
}

/// 不走 `f64::clamp`（运行时上界会链入 `core::fmt::float` 的 panic 格式化表，见 W-7）。
fn clamp_f64(v: f64, lo: f64, hi: f64) -> f64 {
    let hi = hi.max(lo);
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// 窗口缩小时把既有固定像素锚点夹回视口范围，避免从悬停晋升的钉住浮层漂出屏外。
pub(super) fn clamp_anchor_to_viewport(p: &mut AnchorPlacement) -> bool {
    let Some((vw, vh)) = viewport_size() else {
        return false;
    };
    let margin = 8.0;
    let mut changed = false;
    if let Some(w) = parse_px(&p.width) {
        let max_w = (vw - margin * 2.0).max(160.0);
        if w > max_w + 0.5 {
            p.width = format!("{}px", max_w.round() as i64);
            changed = true;
        }
    }
    if let Some(h) = parse_px(&p.height) {
        let max_h = (vh - margin * 2.0).max(120.0);
        if h > max_h + 0.5 {
            p.height = format!("{}px", max_h.round() as i64);
            changed = true;
        }
    }
    let w_est = parse_px(&p.width).unwrap_or(220.0).min(vw - margin * 2.0);
    let h_est = parse_px(&p.height).unwrap_or(180.0).min(vh - margin * 2.0);
    let mut clamp_axis = |val: &mut String, limit: f64| {
        if let Some(cur) = parse_px(val) {
            let max_v = (limit - margin).max(margin);
            let next = clamp_f64(cur, margin, max_v);
            if (next - cur).abs() > 0.5 {
                *val = format!("{}px", next.round() as i64);
                changed = true;
            }
        }
    };
    clamp_axis(&mut p.left, (vw - w_est).max(margin));
    clamp_axis(&mut p.right, (vw - w_est).max(margin));
    clamp_axis(&mut p.top, (vh - h_est).max(margin));
    clamp_axis(&mut p.bottom, (vh - h_est).max(margin));
    changed
}

/// 记牌器行 / 徽章锚定：水平贴齐所在面板外缘（消除缩进行与列表行切换时的横向抖动），纵向对齐当前行。
pub(super) fn panel_anchor_style(
    anchor: &Element,
    max_width: f64,
    min_width: f64,
    min_viewport_share: f64,
    allow_overlap: bool,
) -> Option<AnchorPlacement> {
    let viewport @ (width, height) = viewport_size()?;
    let row = anchor.get_bounding_client_rect();
    if row.width() <= 0.0 || row.height() <= 0.0 {
        return None;
    }
    let clip = anchor
        .closest("#opp-body, #deck-body, #arena-draft-body, #bg-body, .mulligan-drawer-list")
        .ok()
        .flatten()
        .map(|el| el.get_bounding_client_rect());
    let top = clip
        .as_ref()
        .map_or(row.top(), |c| row.top().max(c.top()))
        .max(0.0);
    let bottom = clip
        .as_ref()
        .map_or(row.bottom(), |c| row.bottom().min(c.bottom()))
        .min(height);
    if bottom <= top {
        return None;
    }
    let container = anchor
        .closest(
            ".panel, #mulligan-deck-drawer, #secret-cands, #counters-hub, #arena-draft-stage, #mulligan-stage, #discover-stage",
        )
        .ok()
        .flatten();
    let host_id = container.as_ref().map(Element::id).unwrap_or_default();
    let stage_grid = matches!(host_id.as_str(), "arena-draft-stage" | "mulligan-stage")
        .then(|| {
            anchor
                .closest("#arena-draft-options, #mulligan-options")
                .ok()
                .flatten()
        })
        .flatten();
    // 发现舞台三格宽 95vh，按单格 `.discover-card-stats` 自身左右贴靠可避开炉石三选一卡面且消除胶囊上方死区。
    let host_box = if host_id == "discover-stage" {
        None
    } else {
        stage_grid.as_ref().or(container.as_ref())
    };
    let (x, w) = if let Some(host) = host_box {
        let hb = host.get_bounding_client_rect();
        let left = hb.left().max(0.0);
        let right = hb.right().min(width);
        if right <= left {
            return None;
        }
        (left, right - left)
    } else {
        let left = row.left().max(0.0);
        let right = row.right().min(width);
        if right <= left {
            return None;
        }
        (left, right - left)
    };
    let avoid_ids: &[&str] = match host_id.as_str() {
        "deck-panel" => &[
            "opp-panel",
            "opp-hand-markers",
            "secret-cands",
            "mulligan-options",
            "discover-options",
            "mulligan-deck-drawer",
        ],
        "opp-panel" => &[
            "deck-panel",
            "opp-hand-markers",
            "secret-cands",
            "mulligan-options",
            "discover-options",
            "mulligan-deck-drawer",
        ],
        "arena-draft-panel" => &["arena-draft-stage"],
        "arena-draft-stage" => &["arena-draft-panel"],
        "secret-cands" => &[
            "deck-panel",
            "opp-panel",
            "opp-hand-markers",
            "mulligan-options",
            "discover-options",
            "mulligan-deck-drawer",
        ],
        "mulligan-stage" => &[
            "deck-panel",
            "opp-panel",
            "opp-hand-markers",
            "secret-cands",
            "mulligan-deck-drawer",
        ],
        "mulligan-deck-drawer" => &[
            "deck-panel",
            "opp-panel",
            "opp-hand-markers",
            "secret-cands",
            "mulligan-options",
        ],
        "discover-stage" => &[
            "deck-panel",
            "opp-panel",
            "opp-hand-markers",
            "secret-cands",
        ],
        _ => &[
            "deck-panel",
            "opp-panel",
            "opp-hand-markers",
            "secret-cands",
            "mulligan-options",
            "discover-options",
            "mulligan-deck-drawer",
        ],
    };
    place_anchor(
        Rect {
            x,
            y: top,
            w,
            h: bottom - top,
        },
        viewport,
        max_width,
        min_width,
        min_viewport_share,
        allow_overlap,
        &visible_tracker_rects(avoid_ids),
    )
}

pub(super) fn played_anchor_style(row: &Element) -> Option<AnchorPlacement> {
    panel_anchor_style(row, 936.0, 260.0, 0.56, true)
}

/// 顶栏对手手牌扇形胶囊（`#opp-hand-markers .ohm-chip`）锚定：紧贴当前胶囊下缘展开，避免横向挤压失败或遮挡相邻手牌胶囊。
pub(super) fn hand_marker_anchor_style(chip: &Element, max_width: f64) -> Option<AnchorPlacement> {
    const GAP: f64 = 6.0;
    const MARGIN: f64 = 8.0;
    let (width, height) = viewport_size()?;
    let row = chip.get_bounding_client_rect();
    if row.width() <= 0.0 || row.height() <= 0.0 {
        return None;
    }
    let space_below = height - row.bottom() - GAP - MARGIN;
    let space_above = row.top() - GAP - MARGIN;
    let place_above = space_below < 320.0 && space_above > space_below;
    let top_y = if place_above {
        MARGIN
    } else {
        (row.bottom() + GAP).max(MARGIN)
    };
    let available_h = (if place_above {
        space_above
    } else {
        space_below
    })
    .clamp(180.0, 760.0);
    let mut min_x = MARGIN;
    let mut max_x = (width - MARGIN).max(MARGIN);
    let band_y0 = if place_above {
        (row.top() - 360.0).max(MARGIN)
    } else {
        top_y
    };
    let band_y1 = if place_above {
        row.top()
    } else {
        top_y + 320.0
    };
    for panel in visible_tracker_rects(&["deck-panel", "opp-panel", "secret-cands"])
        .into_iter()
        .filter(|p| p.y < band_y1 && p.y + p.h > band_y0)
    {
        if panel.x + panel.w * 0.5 < width * 0.5 {
            min_x = min_x.max(panel.x + panel.w + GAP);
        } else {
            max_x = max_x.min(panel.x - GAP);
        }
    }
    if max_x - min_x < 240.0 {
        min_x = MARGIN;
        max_x = (width - MARGIN).max(MARGIN);
    }
    let panel_width = (max_x - min_x).min(max_width).max(200.0);
    let ideal_left = row.left() + row.width() * 0.5 - 92.0;
    let left_x = ideal_left.min((max_x - panel_width).max(min_x)).max(min_x);
    let px = crate::overlay::layout::px;
    Some(AnchorPlacement {
        left: px(left_x),
        right: "auto".to_owned(),
        top: if place_above {
            "auto".to_owned()
        } else {
            px(top_y)
        },
        bottom: if place_above {
            px((height - row.top() + GAP).max(MARGIN))
        } else {
            "auto".to_owned()
        },
        width: px(panel_width),
        height: px(available_h),
        side: AnchorSide::Below,
    })
}

fn viewport_size() -> Option<(f64, f64)> {
    let root = crate::bridge::document()?.document_element()?;
    Some((
        f64::from(root.client_width()),
        f64::from(root.client_height()),
    ))
}

/// 局内原生悬停时 `.hm-pool-main` 悬在浮层外侧（204px + 8px 缝隙），须预留视口净空避免被截断。
const NATIVE_ZOOM_RESERVE: f64 = 212.0;

pub(super) fn native_anchor_style(point: Option<[f64; 2]>) -> Option<AnchorPlacement> {
    let viewport @ (width, height) = viewport_size()?;
    let reserve = if width >= 560.0 {
        NATIVE_ZOOM_RESERVE
    } else {
        0.0
    };
    if let Some([x, y]) = point.filter(|[x, y]| (0.0..=1.0).contains(x) && (0.0..=1.0).contains(y))
    {
        let (x, y) = (x * width, y * height);
        // 炉石局内悬停牌会在指针周围放大展示，为其预留完整横向净空。
        let card_width = height * 0.20;
        let left = (x - card_width).max(0.0);
        let right = (x + card_width).min(width);
        let top = (y - height * 0.28).max(0.0);
        let bottom = (y + height * 0.10).min(height);
        let rect = Rect {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        };
        if let Some(placed) = place_anchor_reserved(
            rect,
            viewport,
            720.0,
            160.0,
            0.5,
            true,
            reserve,
            &visible_tracker_rects(&[
                "deck-panel",
                "opp-panel",
                "opp-hand-markers",
                "secret-cands",
                "bg-panel",
                "arena-draft-panel",
                "arena-draft-stage",
                "mulligan-options",
                "discover-options",
                "mulligan-deck-drawer",
            ]),
        ) {
            return Some(placed);
        }
    }
    if let Some(panel) =
        visible_tracker_rects(&["deck-panel", "arena-draft-panel", "bg-panel", "opp-panel"])
            .into_iter()
            .next()
    {
        return place_anchor_reserved(
            panel,
            viewport,
            560.0,
            160.0,
            0.5,
            true,
            reserve,
            &visible_tracker_rects(&[
                "opp-panel",
                "bg-panel",
                "secret-cands",
                "arena-draft-stage",
                "mulligan-options",
                "discover-options",
                "mulligan-deck-drawer",
            ]),
        );
    }
    let px = crate::overlay::layout::px;
    Some(AnchorPlacement {
        left: "auto".to_owned(),
        right: px(24.0),
        top: px(height * 0.16),
        bottom: "auto".to_owned(),
        width: px((width - 32.0 - reserve).clamp(180.0, 560.0)),
        height: px((height * 0.68).clamp(240.0, 760.0)),
        side: AnchorSide::Left,
    })
}

fn visible_tracker_rects(ids: &[&str]) -> Vec<Rect> {
    let Some(doc) = crate::bridge::document() else {
        return Vec::new();
    };
    ids.iter()
        .filter_map(|id| doc.get_element_by_id(id))
        .filter(|element| !element.class_list().contains("hidden"))
        .map(|element| element.get_bounding_client_rect())
        .filter(|bounds| bounds.width() > 0.0 && bounds.height() > 0.0)
        .map(|bounds| Rect {
            x: bounds.left(),
            y: bounds.top(),
            w: bounds.width(),
            h: bounds.height(),
        })
        .collect()
}

#[inline]
fn horiz_overlaps(p: &Rect, x_min: f64, x_max: f64, gap: f64) -> bool {
    x_max > x_min && p.x < x_max + gap && (p.x + p.w) > x_min - gap
}

#[derive(Clone, Copy)]
struct ClearanceCtx<'a> {
    rect: Rect,
    width: f64,
    height: f64,
    max_width: f64,
    min_width: f64,
    outer_reserve: f64,
    base_vt: f64,
    base_ph: f64,
    bottom_anchored: bool,
    avoid: &'a [Rect],
}

fn eval_side_clearance(is_left: bool, raw_avail: f64, c: ClearanceCtx<'_>) -> (f64, f64, f64) {
    const GAP: f64 = 6.0;
    const MARGIN: f64 = 8.0;
    let ClearanceCtx {
        rect,
        width,
        height,
        max_width,
        min_width,
        outer_reserve,
        base_vt,
        base_ph,
        bottom_anchored,
        avoid,
    } = c;
    let cap_w = raw_avail.min(max_width);
    if cap_w < min_width {
        return (raw_avail, base_vt, base_ph);
    }
    let (x_min, x_max) = if is_left {
        let hi = rect.x - GAP;
        ((hi - cap_w).max(MARGIN + outer_reserve), hi)
    } else {
        let lo = rect.x + rect.w + GAP;
        (
            lo,
            (lo + cap_w).min((width - MARGIN - outer_reserve).max(lo)),
        )
    };
    let comfort_w = 380.0_f64.min(max_width).max(min_width);
    let (comfort_min, comfort_max) = if is_left {
        let hi = rect.x - GAP;
        ((hi - comfort_w).max(MARGIN + outer_reserve), hi)
    } else {
        let lo = rect.x + rect.w + GAP;
        (
            lo,
            (lo + comfort_w).min((width - MARGIN - outer_reserve).max(lo)),
        )
    };
    let narrow_at = |vt: f64, ph: f64| {
        let mut clear = raw_avail;
        for panel in avoid
            .iter()
            .filter(|p| p.y < vt + ph && p.y + p.h > vt && horiz_overlaps(p, x_min, x_max, GAP))
        {
            if is_left && panel.x < rect.x - MARGIN {
                clear = clear.min(rect.x - (panel.x + panel.w) - GAP - MARGIN);
            } else if !is_left && panel.x + panel.w > rect.x + rect.w + MARGIN {
                clear = clear.min(panel.x - (rect.x + rect.w) - GAP - MARGIN);
            }
        }
        clear
    };
    let clear = narrow_at(base_vt, base_ph);
    if bottom_anchored && clear < comfort_w {
        let bottom_edge = base_vt + base_ph;
        let upper_floor = avoid
            .iter()
            .filter(|p| {
                p.y < bottom_edge
                    && p.y + p.h > base_vt
                    && p.y + p.h < rect.y - 120.0
                    && horiz_overlaps(p, comfort_min, comfort_max, GAP)
            })
            .fold(base_vt, |acc, p| acc.max(p.y + p.h + GAP));
        let shrunk_ph = (bottom_edge - upper_floor).min(base_ph).max(180.0);
        let shrunk_vt = (bottom_edge - shrunk_ph).max(MARGIN);
        let shrunk_clear = narrow_at(shrunk_vt, shrunk_ph);
        if shrunk_clear > clear && shrunk_clear >= min_width {
            return (shrunk_clear, shrunk_vt, shrunk_ph);
        }
        if clear >= min_width {
            return (clear, base_vt, base_ph);
        }
        return (raw_avail, base_vt, base_ph);
    }
    if clear >= min_width {
        return (clear, base_vt, base_ph);
    }
    if !bottom_anchored {
        let lower_ceiling = |vt: f64, limit: f64| {
            avoid
                .iter()
                .filter(|p| {
                    p.y < limit
                        && p.y + p.h > vt
                        && p.y >= vt + 200.0
                        && horiz_overlaps(p, comfort_min, comfort_max, GAP)
                })
                .fold(limit, |acc, p| acc.min(p.y - GAP))
        };
        let stepped = avoid
            .iter()
            .filter(|p| {
                p.y < base_vt + base_ph
                    && p.y + p.h > base_vt
                    && p.y + p.h < height * 0.45
                    && horiz_overlaps(p, comfort_min, comfort_max, GAP)
            })
            .fold(base_vt, |acc, p| acc.max(p.y + p.h + GAP));
        if stepped > base_vt && height - stepped - MARGIN >= 200.0 {
            let limit = lower_ceiling(stepped, height - MARGIN);
            let ph = (limit - stepped).min(820.0);
            if ph >= 200.0 {
                let stepped_clear = narrow_at(stepped, ph);
                if stepped_clear >= min_width {
                    return (stepped_clear, stepped, ph);
                }
            }
        }
        // 避让位于下半屏的宽舞台浮层（如 #discover-options、#mulligan-deck-drawer）：将浮层高度封顶在其上缘。
        let ceiling = lower_ceiling(base_vt, base_vt + base_ph);
        let capped_ph = ceiling - base_vt;
        if ceiling < base_vt + base_ph && capped_ph >= 200.0 {
            let capped_clear = narrow_at(base_vt, capped_ph);
            if capped_clear >= min_width {
                return (capped_clear, base_vt, capped_ph);
            }
        }
    }
    (raw_avail, base_vt, base_ph)
}

fn place_anchor(
    rect: Rect,
    viewport: (f64, f64),
    max_width: f64,
    min_width: f64,
    min_viewport_share: f64,
    allow_overlap: bool,
    avoid: &[Rect],
) -> Option<AnchorPlacement> {
    place_anchor_reserved(
        rect,
        viewport,
        max_width,
        min_width,
        min_viewport_share,
        allow_overlap,
        0.0,
        avoid,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "锚定计算同时接收矩形、视口、宽高边界、外延净空与避让列表"
)]
fn place_anchor_reserved(
    rect: Rect,
    (width, height): (f64, f64),
    max_width: f64,
    min_width: f64,
    min_viewport_share: f64,
    allow_overlap: bool,
    outer_reserve: f64,
    avoid: &[Rect],
) -> Option<AnchorPlacement> {
    const GAP: f64 = 6.0;
    const MARGIN: f64 = 8.0;
    let px = crate::overlay::layout::px;
    let raw_left = rect.x - GAP - MARGIN - outer_reserve;
    let raw_right = width - (rect.x + rect.w) - GAP - MARGIN - outer_reserve;
    let bottom_anchored = rect.y > height * 0.58;
    let (base_vt, base_ph, bottom_str) = if bottom_anchored {
        let bottom_val = (height - (rect.y + rect.h)).min(height * 0.45).max(MARGIN);
        let ph = (height - bottom_val - MARGIN).min(820.0);
        let vt = (height - bottom_val - ph).max(MARGIN);
        (vt, ph, px(bottom_val))
    } else {
        let min_height = (height * min_viewport_share).clamp(240.0, 800.0);
        let vt = rect.y.min((height - min_height).max(MARGIN)).max(MARGIN);
        let ph = (height - vt - MARGIN).min(820.0);
        (vt, ph, "auto".to_owned())
    };
    let clear_ctx = ClearanceCtx {
        rect,
        width,
        height,
        max_width,
        min_width,
        outer_reserve,
        base_vt,
        base_ph,
        bottom_anchored,
        avoid,
    };
    let (left, left_vt, left_ph) = eval_side_clearance(true, raw_left, clear_ctx);
    let (right, right_vt, right_ph) = eval_side_clearance(false, raw_right, clear_ctx);
    if allow_overlap && left.max(right) < min_width {
        let panel_width = (width - 2.0 * MARGIN - outer_reserve)
            .min(max_width)
            .max(0.0);
        let left_x = rect
            .x
            .min((width - panel_width - MARGIN - outer_reserve).max(MARGIN))
            .max(MARGIN);
        let above = rect.y - 2.0 * MARGIN;
        let below = height - (rect.y + rect.h) - 2.0 * MARGIN;
        let (top_str, bottom_str, available_h) = if below >= 220.0 && below >= above {
            (px(rect.y + rect.h + GAP), "auto".to_owned(), below)
        } else if above >= 220.0 {
            ("auto".to_owned(), px(height - rect.y + GAP), above)
        } else {
            (
                px(MARGIN),
                "auto".to_owned(),
                (height - 2.0 * MARGIN).max(0.0),
            )
        };
        return Some(AnchorPlacement {
            left: px(left_x),
            right: "auto".to_owned(),
            top: top_str,
            bottom: bottom_str,
            width: px(panel_width),
            height: px(available_h.clamp(0.0, 820.0)),
            side: AnchorSide::Below,
        });
    }
    let (left_str, right_str, available, v_top, panel_height, side) =
        if right >= max_width || right >= left {
            (
                px(rect.x + rect.w + GAP),
                "auto".to_owned(),
                right,
                right_vt,
                right_ph,
                AnchorSide::Right,
            )
        } else {
            (
                "auto".to_owned(),
                px(width - rect.x + GAP),
                left,
                left_vt,
                left_ph,
                AnchorSide::Left,
            )
        };
    if available < min_width {
        return None;
    }
    let top_str = if bottom_anchored {
        "auto".to_owned()
    } else {
        px(v_top)
    };
    Some(AnchorPlacement {
        left: left_str,
        right: right_str,
        top: top_str,
        bottom: bottom_str,
        width: px(available.min(max_width)),
        height: px(panel_height),
        side,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_px(s: &str) -> f64 {
        s.strip_suffix("px")
            .and_then(|n| n.parse::<f64>().ok())
            .unwrap_or(0.0)
    }

    #[test]
    fn bottom_right_counter_anchor_ignores_distant_left_opp_panel() {
        // 1920x1080：右下 #deck-counters 徽章，左侧远端 #opp-panel（h=720），右上方 #secret-cands（bottom=255）。
        let deck_badge = Rect {
            x: 1646.0,
            y: 920.0,
            w: 258.0,
            h: 25.0,
        };
        let avoid = [
            Rect {
                x: 16.0,
                y: 0.0,
                w: 252.0,
                h: 720.0,
            },
            Rect {
                x: 1320.0,
                y: 118.0,
                w: 220.0,
                h: 137.0,
            },
        ];
        let p = place_anchor(
            deck_badge,
            (1920.0, 1080.0),
            560.0,
            260.0,
            0.56,
            true,
            &avoid,
        )
        .expect("should place on left of #deck-panel");
        assert!(p.side == AnchorSide::Left);
        let w = parse_px(&p.width);
        let h = parse_px(&p.height);
        assert!(w >= 500.0, "expected width >= 500, got {w}");
        assert!(
            h >= 550.0,
            "distant #opp-panel must not crush height: got {h}"
        );
    }

    #[test]
    fn top_anchored_stepped_ignores_non_overlapping_side_panel() {
        let deck_top_row = Rect {
            x: 1646.0,
            y: 220.0,
            w: 258.0,
            h: 28.0,
        };
        let avoid = [
            Rect {
                x: 16.0,
                y: 40.0,
                w: 252.0,
                h: 420.0,
            },
            Rect {
                x: 1350.0,
                y: 20.0,
                w: 200.0,
                h: 110.0,
            },
        ];
        let p = place_anchor(
            deck_top_row,
            (1920.0, 1080.0),
            560.0,
            260.0,
            0.56,
            true,
            &avoid,
        )
        .expect("should place top-anchored");
        assert!(p.side == AnchorSide::Left);
        assert_eq!(p.top, "220px");
        assert!(parse_px(&p.height) >= 800.0);
    }

    #[test]
    fn native_hover_steps_below_mulligan_options_without_overlap() {
        // 1920x1080 留牌期：悬停中央候选牌，#mulligan-options 横跨 243..1269、纵跨 173..390
        let hovered_card = Rect {
            x: 560.0,
            y: 280.0,
            w: 432.0,
            h: 410.0,
        };
        let mulligan_options = Rect {
            x: 243.0,
            y: 173.0,
            w: 1026.0,
            h: 217.0,
        };
        let deck_panel = Rect {
            x: 1656.0,
            y: 16.0,
            w: 248.0,
            h: 720.0,
        };
        let p = place_anchor(
            hovered_card,
            (1920.0, 1080.0),
            720.0,
            160.0,
            0.5,
            true,
            &[mulligan_options, deck_panel],
        )
        .expect("should step below #mulligan-options");
        let top = parse_px(&p.top);
        assert!(
            top >= mulligan_options.y + mulligan_options.h,
            "tooltip top {top} must clear #mulligan-options bottom {}",
            mulligan_options.y + mulligan_options.h
        );
        assert!(parse_px(&p.width) >= 500.0, "got width {}", p.width);
    }

    #[test]
    fn top_anchored_caps_height_above_discover_options_without_overlap() {
        // 1920x1080 发现期：悬停上中部实体，#discover-options 横跨 320..1600、位于 680..860
        let hovered_card = Rect {
            x: 640.0,
            y: 180.0,
            w: 360.0,
            h: 340.0,
        };
        let discover_options = Rect {
            x: 320.0,
            y: 680.0,
            w: 1280.0,
            h: 180.0,
        };
        let p = place_anchor(
            hovered_card,
            (1920.0, 1080.0),
            720.0,
            160.0,
            0.5,
            true,
            &[discover_options],
        )
        .expect("should cap height above #discover-options");
        let top = parse_px(&p.top);
        let h = parse_px(&p.height);
        assert!(
            top + h <= discover_options.y,
            "tooltip bottom {} must stay above #discover-options top {}",
            top + h,
            discover_options.y
        );
        assert!(h >= 400.0, "expected generous vertical height, got {h}");
    }

    #[test]
    fn native_zoom_reserve_prevents_main_card_viewport_clipping() {
        let right_hovered = Rect {
            x: 1120.0,
            y: 360.0,
            w: 360.0,
            h: 340.0,
        };
        let p_left = place_anchor_reserved(
            right_hovered,
            (1920.0, 1080.0),
            720.0,
            160.0,
            0.5,
            true,
            NATIVE_ZOOM_RESERVE,
            &[],
        )
        .expect("places on left with native reserve");
        assert!(matches!(p_left.side, AnchorSide::Left));
        let right_px = parse_px(&p_left.right);
        let w = parse_px(&p_left.width);
        let left_edge = 1920.0 - right_px - w;
        assert!(
            left_edge >= NATIVE_ZOOM_RESERVE,
            "left edge {left_edge} must leave >= {NATIVE_ZOOM_RESERVE}px for .hm-pool-main"
        );

        let left_hovered = Rect {
            x: 240.0,
            y: 360.0,
            w: 360.0,
            h: 340.0,
        };
        let p_right = place_anchor_reserved(
            left_hovered,
            (1920.0, 1080.0),
            720.0,
            160.0,
            0.5,
            true,
            NATIVE_ZOOM_RESERVE,
            &[],
        )
        .expect("places on right with native reserve");
        assert!(matches!(p_right.side, AnchorSide::Right));
        let l = parse_px(&p_right.left);
        let rw = parse_px(&p_right.width);
        assert!(
            l + rw + NATIVE_ZOOM_RESERVE <= 1920.0,
            "right edge {} + {NATIVE_ZOOM_RESERVE} must fit viewport 1920",
            l + rw
        );
    }
}
