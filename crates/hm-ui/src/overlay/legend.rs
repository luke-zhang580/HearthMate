//! O-07c 图例（TS `overlay.ts` 1380–1468 的 §6.5：工具条 i-question → `#card-pop` 文字模式）。
//!
//! `#card-pop` 只由 w4-zoom 一家管（编排者裁定）：图例经 `zoom::show_text_pop_custom(title, rows, anchor, place)`
//! 进文字模式，与卡牌大图互斥也由它负责；这里只给内容（[`legend_rows`]）与落位（[`place_legend`]）。
//!
//! DOM（TS `showLegend`）：`#card-pop.text-mode > .pop-text > .t(图例) + 17 × .legend-row`，每行前导依次是
//! 五通道色块 `span.sw`（`background` 走 CSSOM）、七枚标记图标 `svg.ic`、五个数据形状 `span.shape.<tone>`，
//! 后面跟一个文字 `span`。落位在按钮正下方、右缘对齐按钮右缘，夹进视口（不是卡牌大图那套偏左落位）。
//!
//! 开关：再点一次图例按钮收起（IR2-F-07）；面板外按下 / 点别的工具 / 锁定时收起。「图例开着」= 本模块记着
//! 开过 **且** zoom 的文字模式还开着——卡牌大图接管 `#card-pop` 后文字模式自然关掉，不必像 TS 那样在卡牌锚点
//! mouseover 时手动「放生」（`releaseLegend`）；计数徽章的文字浮窗也走文字模式，有这个本地标记才不会把它当成图例收掉。

use std::cell::Cell;

use leptos::prelude::*;

use crate::i18n::Tr;

/// 落位的视口边距与按钮下方间距（TS `showLegend`）。
const MARGIN: f64 = 8.0;
const GAP_BELOW: f64 = 6.0;
/// 量不到尺寸（尚未布局）时的兜底（TS `offsetWidth || 220`、`offsetHeight || 260`）。
const W_FALLBACK: f64 = 220.0;
const H_FALLBACK: f64 = 260.0;

/// 五通道（§6.5）：色块颜色 + 文案键。
const LEGEND_CHANNELS: [(&str, &str); 5] = [
    ("legend.ch1", "var(--hm-accent)"),
    ("legend.ch2", "var(--hm-q-gold)"),
    ("legend.ch3", "var(--hm-cost-down)"),
    ("legend.ch4", "var(--hm-text-3)"),
    ("legend.ch5", "var(--hm-ok)"),
];

/// 标记图标（`href` 带 `#`）+ 文案键。「已预备」的图标与对手面板行 / 手牌标记层同源
/// （TS `OPP_HAND_PREPARED_ICON = 'i-bolt'`，IR-F-16）。
const LEGEND_MARKS: [(&str, &str); 7] = [
    ("#i-sparkle", "legend.mark.created"),
    ("#i-gift", "legend.mark.gift"),
    ("#i-forge", "legend.mark.forged"),
    ("#i-steal", "legend.mark.stolen"),
    ("#i-buff", "legend.mark.buffed"),
    ("#i-bolt", "legend.mark.prepared"),
    ("#i-link", "legend.mark.linked"),
];

/// 数据形状（TS `shape(tone)` → `span.shape.<tone>`，CSS `::after` 画 ▲▼●?○）+ 文案键。
const LEGEND_SHAPES: [(&str, &str); 5] = [
    ("shape good", "legend.shape.good"),
    ("shape bad", "legend.shape.bad"),
    ("shape neutral", "legend.shape.neutral"),
    ("shape unknown", "legend.shape.unknown"),
    ("shape sample", "legend.shape.sample"),
];

thread_local! {
    /// 图例开过（TS `legendOpen`）；真正「开着」还要 zoom 的文字模式开着，见模块头
    static LEGEND_OPEN: Cell<bool> = const { Cell::new(false) };
    /// 图例行取词用的句柄：`rows` 在 zoom 宿主的 Owner 下执行，不依赖本包上下文
    static LEGEND_TR: Cell<Option<Tr>> = const { Cell::new(None) };
}

/// 图例此刻占着 `#card-pop`。
fn legend_open() -> bool {
    LEGEND_OPEN.get() && super::zoom::text_pop_open()
}

/// 图例落位（TS `showLegend` 末四行）：按钮正下方、右缘对齐，左右上下夹进视口。
/// `anchor` = (left, bottom, width)，`pop` = (width, height)，`viewport` = (width, height)。
fn legend_place(anchor: (f64, f64, f64), pop: (f64, f64), viewport: (f64, f64)) -> (f64, f64) {
    let (a_left, a_bottom, a_w) = anchor;
    let (w, h) = pop;
    let (v_w, v_h) = viewport;
    let left = (a_left - w + a_w).min(v_w - w - MARGIN).max(MARGIN);
    let top = (a_bottom + GAP_BELOW).min(v_h - h - MARGIN).max(MARGIN);
    (left, top)
}

/// JS `String(n) + 'px'`（TS 模板串 `${n}px`）：走 JS 的数字转串，不链接 Rust 浮点 `Display`（体积规约 W-7）。
fn js_px(v: f64) -> String {
    let mut s = js_sys::Number::from(v)
        .to_string_with_radix(10)
        .map(String::from)
        .unwrap_or_default();
    s.push_str("px");
    s
}

/// 落位回调（交给 zoom：内容上屏后调用，此时量得到弹层尺寸）。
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

/// 图例各行（`.pop-text` 里 `.t` 之后的部分）：zoom 在自己的宿主下渲染它。
fn legend_rows() -> AnyView {
    let tr = LEGEND_TR.get().unwrap_or_default();
    let channels = LEGEND_CHANNELS
        .iter()
        .map(|&(key, color)| {
            view! {
                <div class="legend-row">
                    <span class="sw" style:background=color></span>
                    <span>{tr.t(key)}</span>
                </div>
            }
            .into_any()
        })
        .collect_view();
    let marks = LEGEND_MARKS
        .iter()
        .map(|&(href, key)| {
            view! {
                <div class="legend-row">
                    <svg class="ic" aria-hidden="true">
                        <use href=href></use>
                    </svg>
                    <span>{tr.t(key)}</span>
                </div>
            }
            .into_any()
        })
        .collect_view();
    let shapes = LEGEND_SHAPES
        .iter()
        .map(|&(class, key)| {
            view! {
                <div class="legend-row">
                    <span class=class aria-hidden="true"></span>
                    <span>{tr.t(key)}</span>
                </div>
            }
            .into_any()
        })
        .collect_view();
    view! { {channels} {marks} {shapes} }.into_any()
}

/// 打开图例（TS `showLegend`），锚在被点的图例按钮上。先完整收起卡牌大图会话（TS `cardPopCtl.hide()` → `onHide`
/// → `popSynergy.clear()`，审计 a #110）：文字模式本身只清卡图会话、不发 `onHide`，不先收的话悬停 / 钉住那张牌的
/// 协同描边会一直亮到图例收起。
fn show_legend(tr: Tr, anchor: &web_sys::HtmlElement) {
    crate::components::card_zoom::hide_card_zoom();
    LEGEND_TR.set(Some(tr));
    LEGEND_OPEN.set(true);
    let title = tr.now().text("legend.title");
    super::zoom::show_text_pop_custom(&title, legend_rows, anchor, place_legend);
}

/// 收起图例（TS `hideLegend`）：图例没开着时什么也不做（不碰计数徽章的文字浮窗、也不碰卡牌大图）。
pub(crate) fn hide_legend() {
    let open = legend_open();
    LEGEND_OPEN.set(false);
    if open {
        super::zoom::hide_text_pop();
    }
}

/// 图例按钮：开着就收起，否则打开（IR2-F-07：图例按钮是开关）。
pub(crate) fn toggle_legend(tr: Tr, anchor: &web_sys::HtmlElement) {
    if legend_open() {
        hide_legend();
    } else {
        show_legend(tr, anchor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 图例 17 行：五通道 / 七标记 / 五形状，文案键都在 `legend.*` 下；「已预备」用 i-bolt（overlayR5Dom ④）。
    #[test]
    fn legend_tables_match_ts() {
        assert_eq!(
            LEGEND_CHANNELS.len() + LEGEND_MARKS.len() + LEGEND_SHAPES.len(),
            17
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

    /// 审计 a #110（源码锁）：打开图例前先完整收起卡牌大图（含 `onHide` 清协同高亮），再进文字模式——同 TS `showLegend`
    /// 的 `cardPopCtl.hide()` 在前。
    #[test]
    fn show_legend_hides_card_zoom_first() {
        const SRC: &str = include_str!("legend.rs");
        let head = ["fn show_legend", "(tr: Tr"].concat();
        let Some(start) = SRC.find(&head) else {
            panic!("找不到 show_legend");
        };
        let body = &SRC[start..];
        let body = &body[..body.find("\n}\n").unwrap_or(body.len())];
        let hide = body.find("card_zoom::hide_card_zoom()");
        let open = body.find("show_text_pop_custom(");
        assert!(
            matches!((hide, open), (Some(h), Some(o)) if h < o),
            "先 hide_card_zoom 再 show_text_pop_custom"
        );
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
