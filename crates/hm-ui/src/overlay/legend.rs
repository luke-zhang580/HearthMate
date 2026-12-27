//! 工具条的文字图例。

use std::cell::Cell;

use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::ctx::{use_overlay, PanelName};

/// 落位的视口边距与按钮下方间距。
const MARGIN: f64 = 8.0;
const GAP_BELOW: f64 = 6.0;
/// 量不到尺寸（尚未布局）时的兜底。
const W_FALLBACK: f64 = 220.0;
const H_FALLBACK: f64 = 260.0;

/// 五通道：色块颜色 + 文案键。
const LEGEND_CHANNELS: [(&str, &str); 5] = [
    ("legend.ch1", "var(--hm-accent)"),
    ("legend.ch2", "var(--hm-q-gold)"),
    ("legend.ch3", "var(--hm-cost-down)"),
    ("legend.ch4", "var(--hm-text-3)"),
    ("legend.ch5", "var(--hm-ok)"),
];

/// 标记图标（`href` 带 `#`）+ 文案键。「已预备」与对手面板行（`opp/hand.rs`）/ 手牌标记层
/// （`stage/hand_markers.rs`）用同一枚 `#i-bolt`，三处各自写死，改要一起改。
const LEGEND_MARKS: [(&str, &str); 8] = [
    ("#i-sparkle", "legend.mark.created"),
    ("#i-gift", "legend.mark.gift"),
    ("#i-forge", "legend.mark.forged"),
    ("#i-steal", "legend.mark.stolen"),
    ("#i-buff", "legend.mark.buffed"),
    ("#i-bolt", "legend.mark.prepared"),
    ("#i-link", "legend.mark.linked"),
    ("#i-ok", "legend.mark.conditionMet"),
];

/// 数据形状（`span.shape.<tone>`，CSS `::after` 画 ▲▼●）+ 文案键。
const LEGEND_SHAPES: [(&str, &str); 3] = [
    ("shape good", "legend.shape.good"),
    ("shape bad", "legend.shape.bad"),
    ("shape neutral", "legend.shape.neutral"),
];

/// 图例落位：按钮正下方、右缘对齐，左右上下夹进视口。
/// `anchor` = (left, bottom, width)，`pop` = (width, height)，`viewport` = (width, height)。
fn legend_place(anchor: (f64, f64, f64), pop: (f64, f64), viewport: (f64, f64)) -> (f64, f64) {
    let (a_left, a_bottom, a_w) = anchor;
    let (w, h) = pop;
    let (v_w, v_h) = viewport;
    let left = (a_left - w + a_w).min(v_w - w - MARGIN).max(MARGIN);
    let top = (a_bottom + GAP_BELOW).min(v_h - h - MARGIN).max(MARGIN);
    (left, top)
}

/// JS `String(n) + 'px'`：走 JS 的数字转串，不链接 Rust 浮点 `Display`（`cargo xtask ui-size` 查：两个 wasm 包都
/// 不得链入 Rust 浮点格式化）。
fn js_px(v: f64) -> String {
    let mut s = js_sys::Number::from(v)
        .to_string_with_radix(10)
        .map(String::from)
        .unwrap_or_default();
    s.push_str("px");
    s
}

/// 内容上屏后测量图例并定位。
fn place_legend(pop: &web_sys::HtmlElement, anchor: &web_sys::DomRect) {
    let measured = |v: i32| (v > 0).then(|| f64::from(v));
    let w = measured(pop.offset_width()).unwrap_or(W_FALLBACK);
    let h = measured(pop.offset_height()).unwrap_or(H_FALLBACK);
    let viewport = web_sys::window().map_or((0.0, 0.0), |win| {
        let read = |v: Result<wasm_bindgen::JsValue, wasm_bindgen::JsValue>| {
            v.ok().and_then(|v| v.as_f64()).unwrap_or(0.0)
        };
        (read(win.inner_width()), read(win.inner_height()))
    });
    let (left, top) = legend_place(
        (anchor.left(), anchor.bottom(), anchor.width()),
        (w, h),
        viewport,
    );
    let style = pop.style();
    let _l = style.set_property("left", &js_px(left));
    let _t = style.set_property("top", &js_px(top));
}

use super::dom::{append_svg_ic, append_text_span as append_span};

#[inline(never)]
fn render_legend_dom(host: &web_sys::Element, i18n: &crate::i18n::I18n) {
    let Some(doc) = host.owner_document() else {
        return;
    };
    host.set_inner_html("");
    if let Ok(title) = doc.create_element("div") {
        title.set_class_name("t");
        title.set_text_content(Some(&i18n.text("legend.title")));
        let _ = host.append_child(&title);
    }
    for &(key, color) in &LEGEND_CHANNELS {
        let Ok(row) = doc.create_element("div") else {
            continue;
        };
        row.set_class_name("legend-row");
        if let Ok(sw) = doc.create_element("span") {
            sw.set_class_name("sw");
            if let Some(h) = sw.dyn_ref::<web_sys::HtmlElement>() {
                let _ = h.style().set_property("background", color);
            }
            let _ = row.append_child(&sw);
        }
        append_span(&doc, &row, &i18n.text(key));
        let _ = host.append_child(&row);
    }
    for &(href, key) in &LEGEND_MARKS {
        let Ok(row) = doc.create_element("div") else {
            continue;
        };
        row.set_class_name("legend-row");
        append_svg_ic(&doc, &row, href);
        append_span(&doc, &row, &i18n.text(key));
        let _ = host.append_child(&row);
    }
    for &(class, key) in &LEGEND_SHAPES {
        let Ok(row) = doc.create_element("div") else {
            continue;
        };
        row.set_class_name("legend-row");
        if let Ok(sh) = doc.create_element("span") {
            sh.set_class_name(class);
            let _ = sh.set_attribute("aria-hidden", "true");
            let _ = row.append_child(&sh);
        }
        append_span(&doc, &row, &i18n.text(key));
        let _ = host.append_child(&row);
    }
}

thread_local! {
    static OPEN: Cell<Option<RwSignal<Option<PanelName>>>> = const { Cell::new(None) };
    static GENERATION: Cell<u64> = const { Cell::new(0) };
}

#[component]
pub(super) fn LegendPop() -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let open = RwSignal::new(None);
    let inner = NodeRef::<leptos::html::Div>::new();
    OPEN.set(Some(open));
    crate::state::fx(move |_| {
        if open.get().is_some_and(|panel| !ctx.panel_shown(panel)) {
            open.set(None);
        }
    });
    crate::state::fx(move |_| {
        let i18n = tr.tracked();
        if let Some(el) = inner.get() {
            render_legend_dom(&el, &i18n);
        }
    });
    view! {
        <div id="legend-pop" hidden=move || open.get().is_none()>
            <div class="pop-text" node_ref=inner></div>
        </div>
    }
    .into_any()
}

pub(crate) fn hide_legend() {
    if let Some(open) = OPEN.get() {
        open.set(None);
    }
}

pub(crate) fn toggle_legend(panel: PanelName, anchor: &web_sys::HtmlElement) {
    let Some(open) = OPEN.get() else { return };
    if open.get_untracked() == Some(panel) {
        hide_legend();
        return;
    }
    let generation = GENERATION.get().wrapping_add(1);
    GENERATION.set(generation);
    open.set(Some(panel));
    let anchor = anchor.clone();
    request_animation_frame(move || {
        if open.get_untracked() != Some(panel)
            || GENERATION.get() != generation
            || !anchor.is_connected()
        {
            return;
        }
        if let Some(pop) = crate::bridge::document()
            .and_then(|d| d.get_element_by_id("legend-pop"))
            .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
        {
            place_legend(&pop, &anchor.get_bounding_client_rect());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 图例 16 行：五通道 / 八标记 / 三形状，文案键都在 `legend.*` 下；「已预备」用 i-bolt，
    /// 「条件已满足」用 i-ok（卡组行标记）。
    #[test]
    fn legend_tables_match_ts() {
        assert_eq!(
            LEGEND_CHANNELS.len() + LEGEND_MARKS.len() + LEGEND_SHAPES.len(),
            16
        );
        for (key, color) in LEGEND_CHANNELS {
            assert!(key.starts_with("legend.ch"), "{key}");
            assert!(color.starts_with("var(--hm-"), "{color}");
        }
        assert_eq!(
            LEGEND_MARKS
                .iter()
                .find(|m| m.1 == "legend.mark.prepared")
                .map(|m| m.0),
            Some("#i-bolt")
        );
        for (href, _) in LEGEND_MARKS {
            assert!(href.starts_with("#i-"), "{href}");
        }
        for (class, key) in LEGEND_SHAPES {
            // 形状类与文案键同一个 tone（`shape good` ↔ `legend.shape.good`）
            let tone = class.strip_prefix("shape ");
            assert!(tone.is_some(), "{class}");
            assert_eq!(key.strip_prefix("legend.shape."), tone);
        }
    }

    #[test]
    fn legend_sits_below_anchor_right_aligned() {
        // 按钮 (1500, 下缘 60) 宽 20；图例 220×260；视口 1920×1080：右缘对齐 1520
        assert_eq!(
            legend_place((1500.0, 60.0, 20.0), (220.0, 260.0), (1920.0, 1080.0)),
            (1300.0, 66.0)
        );
    }

    #[test]
    fn legend_is_clamped_into_viewport() {
        // 贴左：left 夹到 8
        assert_eq!(
            legend_place((10.0, 60.0, 20.0), (220.0, 260.0), (1920.0, 1080.0)).0,
            8.0
        );
        // 贴底：top 夹到 1080 − 260 − 8
        assert_eq!(
            legend_place((500.0, 1000.0, 20.0), (220.0, 260.0), (1920.0, 1080.0)).1,
            812.0
        );
        // 视口比图例还窄：先夹右再夹左，左边距优先
        assert_eq!(
            legend_place((50.0, 60.0, 20.0), (220.0, 260.0), (200.0, 1080.0)).0,
            8.0
        );
    }
}
