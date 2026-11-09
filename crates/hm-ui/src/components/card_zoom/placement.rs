//! 落位：大图相对锚点矩形的放置（优先侧放不下翻到另一侧、夹进视口边距）、视口尺寸与锚点矩形的现量，
//! 以及按上次写入的数值逐轴决定这次写不写 left / top。

use super::*;

/// 卡牌弹窗坐标：先放优先侧，放不下翻到另一侧，再夹进视口边距。
pub(super) fn card_pop_position(p: &PopPlacement) -> (f64, f64) {
    let mut x = if p.prefer_left {
        p.anchor_left - p.pop_w - p.gap
    } else {
        p.anchor_right + p.gap
    };
    if p.prefer_left {
        if x < p.margin {
            x = p.anchor_right + p.gap;
        }
        if x + p.pop_w > p.inner_w - p.margin {
            x = p.margin.max(p.inner_w - p.pop_w - p.margin);
        }
    } else {
        if x + p.pop_w > p.inner_w - p.margin {
            x = p.anchor_left - p.pop_w - p.gap;
        }
        if x < p.margin {
            x = p.margin.max(p.inner_w - p.pop_w - p.margin);
        }
    }
    let mut y = p.anchor_top;
    if y + p.pop_h > p.inner_h - p.margin {
        y = p.margin.max(p.inner_h - p.pop_h - p.margin);
    }
    if y < p.margin {
        y = p.margin;
    }
    (x, y)
}

impl AnchorBox {
    pub(super) fn of(rect: &DomRect) -> Self {
        Self {
            left: rect.left(),
            right: rect.right(),
            top: rect.top(),
        }
    }
}

pub(super) fn viewport_size() -> (f64, f64) {
    let Some(win) = web_sys::window() else {
        return (0.0, 0.0);
    };
    let read = |v: Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>| {
        v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0)
    };
    (read(win.inner_width()), read(win.inner_height()))
}

pub(super) fn positive_or(value: f64, fallback: f64) -> f64 {
    if value > 0.0 {
        value
    } else {
        fallback
    }
}

/// 锚点当前矩形：锚点还在 DOM 里就现量（并记下），否则用最近一次的矩形。
pub(super) fn current_anchor_box() -> Option<AnchorBox> {
    let (anchor, fallback) = with_session(|s| (s.anchor.clone(), s.anchor_box));
    match anchor.filter(|a| a.is_connected()) {
        Some(el) => {
            let rect = AnchorBox::of(&el.get_bounding_client_rect());
            with_session(|s| s.anchor_box = Some(rect));
            Some(rect)
        }
        None => fallback,
    }
}

/// 悬浮层先裁高，再测量弹层尺寸，量不到时使用
/// 270×360 回退尺寸；主窗靠右、悬浮层偏左，通过 CSSOM 写 left / top。
pub(super) fn position_now() {
    if !pop_visible() {
        return;
    }
    let (Some(pop), Some(anchor)) = (pop_element(), current_anchor_box()) else {
        return;
    };
    let ovl = overlay();
    if let Some(o) = ovl {
        (o.ops.fit)(&pop);
    }
    place_pop(&pop, anchor, ovl.is_some());
}

/// 按锚点矩形计算弹层坐标，通过 CSSOM 写入 left / top。
pub(super) fn place_pop(pop: &HtmlElement, anchor: AnchorBox, prefer_left: bool) {
    let (inner_w, inner_h) = viewport_size();
    let (x, y) = card_pop_position(&PopPlacement {
        prefer_left,
        anchor_left: anchor.left,
        anchor_right: anchor.right,
        anchor_top: anchor.top,
        pop_w: positive_or(f64::from(pop.offset_width()), POP_W_FALLBACK),
        pop_h: positive_or(f64::from(pop.offset_height()), POP_H_FALLBACK),
        inner_w,
        inner_h,
        gap: POP_GAP,
        margin: POP_MARGIN,
    });
    // 位置没变就不写（悬浮层每帧 reconcile 都会走到这里；写同值也算一条 style 变更，`#card-pop` 的 style 变更又让命中
    // 矩形重采）。按上次写入的数值比较，不回读 CSSOM 序列化文本；缩放后的小数坐标
    // 可能被浏览器格式化为不同文本，不能据文本相等判断坐标是否改变。
    let writes = with_session(|s| place_step(&mut s.placed, (x, y)));
    let style = pop.style();
    for (prop, value) in writes.into_iter().flatten() {
        // JS `${n}px` 同口径（不链 Rust 浮点格式化）
        let mut value = super::super::js_number_text(value);
        value.push_str("px");
        if let Err(err) = style.set_property(prop, &value) {
            leptos::logging::warn!("[hm-ui] 卡牌大图定位 {prop} 失败：{err:?}");
        }
    }
}

/// left/top 分别与上次写入数值比较，变化才写；无上次记录（新会话、收起或
/// 文字浮窗接管后）两条都写。
pub(super) fn place_changes(prev: Option<(f64, f64)>, next: (f64, f64)) -> [bool; 2] {
    match prev {
        Some((px, py)) => [px != next.0, py != next.1],
        None => [true, true],
    }
}

/// 根据 place_changes 得到本次需写入的轴，并将当前坐标保存为
/// 「上次」（会话里的 `placed`）。
pub(super) fn place_step(
    placed: &mut Option<(f64, f64)>,
    at: (f64, f64),
) -> [Option<(&'static str, f64)>; 2] {
    let [left, top] = place_changes(placed.replace(at), at);
    [left.then_some(("left", at.0)), top.then_some(("top", at.1))]
}
