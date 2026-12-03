//! 池浮层的锚点定位与可视区避让计算。

use web_sys::Element;

use crate::overlay::geometry::Rect;

#[derive(Clone, Default, PartialEq)]
pub(super) struct AnchorPlacement {
    pub(super) left: String,
    pub(super) right: String,
    pub(super) top: String,
    pub(super) width: String,
    pub(super) height: String,
}

pub(super) fn anchor_style(
    anchor: &Element,
    max_width: f64,
    min_width: f64,
    min_viewport_share: f64,
    allow_overlap: bool,
) -> Option<AnchorPlacement> {
    let rect = anchor.get_bounding_client_rect();
    place_anchor(
        Rect {
            x: rect.left(),
            y: rect.top(),
            w: rect.width(),
            h: rect.height(),
        },
        viewport_size()?,
        max_width,
        min_width,
        min_viewport_share,
        allow_overlap,
        &[],
    )
}

pub(super) fn played_anchor_style(row: &Element) -> Option<AnchorPlacement> {
    let viewport @ (width, height) = viewport_size()?;
    let body = row
        .closest("#opp-body")
        .ok()
        .flatten()?
        .get_bounding_client_rect();
    let row = row.get_bounding_client_rect();
    let left = row.left().max(body.left()).max(0.0);
    let top = row.top().max(body.top()).max(0.0);
    let right = row.right().min(body.right()).min(width);
    let bottom = row.bottom().min(body.bottom()).min(height);
    if right <= left || bottom <= top {
        return None;
    }
    let x = body.left().max(0.0);
    let panel = Rect {
        x,
        y: top,
        w: body.right().min(width) - x,
        h: bottom - top,
    };
    place_anchor(
        panel,
        viewport,
        760.0,
        320.0,
        0.72,
        true,
        &visible_tracker_rects(&["deck-panel"]),
    )
}

fn viewport_size() -> Option<(f64, f64)> {
    let root = crate::bridge::document()?.document_element()?;
    Some((
        f64::from(root.client_width()),
        f64::from(root.client_height()),
    ))
}

pub(super) fn native_anchor_style([x, y]: [f64; 2]) -> Option<AnchorPlacement> {
    if !(0.0..=1.0).contains(&x) || !(0.0..=1.0).contains(&y) {
        return None;
    }
    let viewport @ (width, height) = viewport_size()?;
    let (x, y) = (x * width, y * height);
    // Hearthstone enlarges the hovered card around the cursor. Keep enough
    // space for that card at the client scale, including when the cursor is
    // near one of its edges. The upper extent also lets a narrow layout put
    // the pool above a card in the player's hand.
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
    place_anchor(
        rect,
        viewport,
        550.0,
        160.0,
        0.5,
        true,
        &visible_tracker_rects(&["deck-panel", "opp-panel"]),
    )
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

fn place_anchor(
    rect: Rect,
    (width, height): (f64, f64),
    max_width: f64,
    min_width: f64,
    min_viewport_share: f64,
    allow_overlap: bool,
    avoid: &[Rect],
) -> Option<AnchorPlacement> {
    let mut left = rect.x - 16.0;
    let mut right = width - (rect.x + rect.w) - 16.0;
    // Rows near the bottom still need room for several full cards in the pinned grid.
    let min_height = (height * min_viewport_share).clamp(240.0, 800.0);
    let top = rect.y.min((height - min_height).max(8.0)).max(8.0);
    let panel_height = (height - top - 8.0).min(800.0);
    let (mut clear_left, mut clear_right) = (left, right);
    for panel in avoid
        .iter()
        .filter(|panel| panel.y < top + panel_height && panel.y + panel.h > top)
    {
        let edge = panel.x + panel.w;
        if panel.x < rect.x - 8.0 {
            clear_left = clear_left.min(rect.x - edge - 16.0);
        }
        if edge > rect.x + rect.w + 8.0 {
            clear_right = clear_right.min(panel.x - (rect.x + rect.w) - 16.0);
        }
    }
    if clear_left.max(clear_right) >= min_width {
        (left, right) = (clear_left, clear_right);
    }
    let px = crate::overlay::layout::px;
    let (left, right, available) = if allow_overlap && left.max(right) < min_width {
        // In a narrow tracker window, place the panel below or above the
        // clicked row if that leaves enough room to show a card.
        let panel_width = (width - 24.0).min(max_width).max(0.0);
        let above = rect.y - 16.0;
        let below = height - (rect.y + rect.h) - 16.0;
        let (top, available) = if below >= 240.0 && below >= above {
            (rect.y + rect.h + 8.0, below)
        } else if above >= 240.0 {
            (8.0, above)
        } else {
            (8.0, height - 16.0)
        };
        return Some(AnchorPlacement {
            // Auto inline margins center the final width, including compact card groups.
            left: px(0.0),
            right: px(0.0),
            top: px(top),
            width: px(panel_width),
            height: px(available.clamp(0.0, 800.0)),
        });
    } else if right >= max_width || right >= left {
        (px(rect.x + rect.w + 8.0), "auto".to_owned(), right)
    } else {
        ("auto".to_owned(), px(width - rect.x + 8.0), left)
    };
    if available < min_width {
        return None;
    }
    Some(AnchorPlacement {
        left,
        right,
        top: px(top),
        width: px(available.min(max_width)),
        height: px(panel_height),
    })
}
