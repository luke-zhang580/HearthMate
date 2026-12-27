//! 对手手牌标记层 `#opp-hand-markers`。
//!
//! 门与胶囊内容是宿主的：`OverlayVM.panels.oppHandMarkers`（悬浮层与开关都开着、构筑对局中、对手有手牌）+
//! `OverlayVM.handMarkers`（逐张入手回合 / 来源角标 / 预备 / 宝石 / 卡名缩写 / 增益计数 / 久持，拥挤态已裁好，
//! `hm_core::overlay_stage`）。`chips[i]` 与 `opp.hand[i]` 同下标：联动锚点（`data-card-id` / 候选池三件套）
//! 与悬停键值表读 `opp.hand[i]` 的原始字段（来源档用宿主的 `sourceKind`，入手回合用胶囊上宿主给的 `round`）。
//!
//! 前端只做几何：舞台 `min(W,H) × 0.1H` 居中方形条（`hand_markers_stage_rect`，兼容已有的保存位置），
//! 每枚胶囊 `left: calc(50% + Lvh); top: Tvh`（Firestone 扇形表 `hand_arc_offset_vh`）、`--ohm-z` 叠序，以及拥挤错排：
//! 量每枚胶囊的实测盒（`offsetWidth` / `offsetHeight`，量不到按 overlay.css 盒模型估），交给
//! `opp_hand_marker_drops` 排，结果写成 `margin-top` / `data-drop` / `.lower`（`transform` 是 [LOCK]）。
//! 量在 `request_animation_frame` 里做（帧应用的 DOM 更新都落定之后、绘制之前），先量全部再一次写回。
//! 缩放只作用到胶囊自身（`--ohm-scale`），舞台恒 1:1。
//!
//! 胶囊列表是按下标的带键 `<For>`：对手抽 / 打一张只增删末尾那一枚，其余胶囊按值原位改（扇形落位随张数变，本就要改
//! `left` / `top`），不整列重建。
//!
//! [LOCK] 舞台不挂 `.panel`；只有 `.ohm-chip` 吃指针（穿透白名单在 `hm_contract::overlay`）。

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use hm_contract::opp_panel::OppHandSource;
use hm_contract::overlay_stage::{OppHandMarkerBadge, OppHandMarkerChipVM, OppHandMarkersVM};
use hm_contract::types::OppHandCardVM;
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;
use wasm_bindgen::JsCast;

use super::{
    dom_el, dom_svg_use, dom_text, install_stage_style, px, stage_pos, StageStyle, STAGE_MARGIN,
};
use crate::components::card_art_tile_url;
use crate::i18n::Tr;
use crate::overlay::ctx::{memo_step, use_overlay, OverlayCtx};
use crate::overlay::drag::{bind_stage_drag, StageKey};
use crate::overlay::frame::OvlSettings;
use crate::overlay::geometry::{
    arena_draft_stage_pos, hand_arc_offset_vh, hand_markers_stage_rect, js_round,
    opp_hand_marker_drops, opp_hand_marker_font_px, OhmChipBox,
};
use crate::overlay::layout::{on_frame, settled_epoch, track_settled, use_viewport, Viewport};
use crate::overlay::opp::hand_drawer_tip;
use crate::pages::js_num;
use crate::ui_text;

/// 「已预备」角标图标（对手面板行 `opp/hand.rs`、胶囊（本文件）与图例 `legend.rs` 三处各自写死同一个 `i-bolt`，改要一起改）。
const PREPARED_ICON: &str = "#i-bolt";
/// 增益角标图标。
const BUFF_ICON: &str = "#i-buff";
/// 错排最多下移几排（`opp_hand_marker_drops` 的 `max_drop`）。
const MAX_DROP: u32 = 4;
/// 胶囊里的图标（`.ic`）是 16px 定宽，不随胶囊字号缩放（tokens.css `.ic`）。
const OHM_ICON_PX: f64 = 16.0;

/// 来源角标 → 图标（优先级由宿主排好）。
const fn badge_icon(b: OppHandMarkerBadge) -> &'static str {
    match b {
        OppHandMarkerBadge::Stolen => "#i-steal",
        OppHandMarkerBadge::Forged => "#i-forge",
        OppHandMarkerBadge::Gift => "#i-gift",
        OppHandMarkerBadge::Created => "#i-sparkle",
        OppHandMarkerBadge::Recovered => "#i-undo",
        OppHandMarkerBadge::Dredged => "#i-dredge",
    }
}

/// 来源档 → 文案键。
const fn source_key(s: OppHandSource) -> &'static str {
    match s {
        OppHandSource::Start => "overlay.oppHandStart",
        OppHandSource::Drawn => "overlay.oppHandDrawn",
        OppHandSource::Recovered => "overlay.oppHandRecovered",
        OppHandSource::Created => "legend.mark.created",
        OppHandSource::Stolen => "legend.mark.stolen",
    }
}

/// 标记层的内容（门开着才有）：独立面板窗里恒 `None`。
///
/// 在借用上与上一份比较（[`memo_step`]）：`overlay` 子树别处变了（场景、显隐门、留牌格等）不克隆、不通知。
fn markers_vm(ctx: OverlayCtx) -> Memo<Option<OppHandMarkersVM>> {
    let solo = ctx.solo.is_some();
    crate::state::memo_owning(move |prev: Option<Option<OppHandMarkersVM>>| {
        if solo {
            return memo_step(prev, None);
        }
        ctx.frame.overlay.with(|o| {
            let next = o
                .as_ref()
                .filter(|o| o.panels.opp_hand_markers)
                .and_then(|o| o.hand_markers.as_ref());
            memo_step(prev, next)
        })
    })
}

/// 舞台几何 + `--ohm-scale`。
fn stage_style(ctx: OverlayCtx, vp: Viewport, el: &web_sys::Element) -> Option<StageStyle> {
    let (saved, scale) = ctx.frame.settings.with(|s| {
        s.as_ref()
            .map(|s| (s.overlay_pos_opp_hand_markers.clone(), s.overlay_scale))
    })?;
    let rect = hand_markers_stage_rect(vp.w, vp.h);
    let saved = stage_pos(el, saved);
    let pos = arena_draft_stage_pos(Some(&saved), &rect, vp.w, vp.h, STAGE_MARGIN);
    Some(StageStyle::new("--ohm-scale", scale, false, &rect, pos))
}

/// `#opp-hand-markers`：容纳逐张手牌的标记胶囊与左上角拖柄。
#[component]
pub(crate) fn OppHandMarkers() -> AnyView {
    let ctx = use_overlay();
    let vm = markers_vm(ctx);
    let shown = crate::state::memo(move |_| vm.with(Option::is_some));
    let count = crate::state::memo(move |_| vm.with(|v| v.as_ref().map_or(0, |v| v.chips.len())));
    let vp = use_viewport();
    let layout = RwSignal::new(ChipLayout::default());
    let stage_ref = NodeRef::<leptos::html::Div>::new();
    let handle_ref = NodeRef::<leptos::html::Div>::new();
    let chips_ref = NodeRef::<leptos::html::Div>::new();
    bind_stage_drag(StageKey::OppHandMarkers, stage_ref, handle_ref);
    install_stage_style(stage_ref, shown, move |el| stage_style(ctx, vp.get(), el));
    install_relayout(ctx, size_keys(ctx, vm), vp, chips_ref, layout);

    view! {
        <div
            id="opp-hand-markers"
            class="ohm-stage"
            class:hidden=move || !shown.get()
            aria-hidden=move || if shown.get() { "false" } else { "true" }
            node_ref=stage_ref
        >
            <div
                class="ohm-handle"
                id="opp-hand-markers-handle"
                role="button"
                tabindex="0"
                data-i18n-aria="a11y.dragOppHandMarkers"
                aria-label=ctx.tr.t("a11y.dragOppHandMarkers")
                title=ctx.tr.t("a11y.dragOppHandMarkers")
                node_ref=handle_ref
            >
                <svg class="ic xs" aria-hidden="true">
                    <use href="#i-drag"></use>
                </svg>
                <span class="handle-label" data-i18n="overlay.oppHandMarkers" aria-hidden="true">
                    {ctx.tr.t("overlay.oppHandMarkers")}
                </span>
            </div>
            <div
                class="ohm-chips"
                id="opp-hand-markers-chips"
                on:error:capture=move |ev| {
                    if let Some(el) = ev
                        .target()
                        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
                        .filter(|el| el.class_list().contains("ohm-art"))
                    {
                        el.remove();
                    }
                }
                node_ref=chips_ref
            >
                {move || {
                    (0..count.get())
                        .map(move |i| marker_chip(i, count, vm, layout).into_any())
                        .collect::<Vec<AnyView>>()
                }}
            </div>
        </div>
    }
    .into_any()
}

/* ───────────────────────── 拥挤错排 ───────────────────────── */

/// 错排结果：每枚胶囊下移几排 + 每排的像素（最高胶囊的屏上高度 + 2）。
#[derive(Clone, Debug, Default, PartialEq)]
struct ChipLayout {
    drops: Vec<u32>,
    row_step: f64,
}

/// 胶囊里一格的种类（按 class 分四支）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ChipPart {
    /// 回合 / 卡名：按字符宽估
    Text,
    /// 费用宝石：至少 1.35em 见方
    Gem,
    /// 24px 圆形卡图头像
    Art,
    /// 拥挤态 16px 迷你圆形卡图头像
    ArtMini,
    /// 来源 / 预备角标（`.ohm-src`）：16px 图标
    Icon,
    /// 增益 / 预备减费角标：图标 + 计数
    Buff,
}

/// 子节点 class → 种类（判定先后：宝石 → 头像 → 带数预备/增益 → 角标 → 其余按文字）。
fn part_kind(class: &str) -> ChipPart {
    let has = |name: &str| class.split_ascii_whitespace().any(|t| t == name);
    if has("ohm-gem") {
        ChipPart::Gem
    } else if has("ohm-art") {
        if has("mini") {
            ChipPart::ArtMini
        } else {
            ChipPart::Art
        }
    } else if has("ohm-buff") || (has("ohm-prep") && has("has-num")) {
        ChipPart::Buff
    } else if has("ohm-src") {
        ChipPart::Icon
    } else {
        ChipPart::Text
    }
}

/// 字符宽（em）：CJK 全宽（码点 ≥ U+2E80）按 1em，其余按 0.6em（胶囊字重 600、等宽数字）。
fn text_em(text: &str) -> f64 {
    text.chars()
        .map(|ch| if u32::from(ch) >= 0x2e80 { 1.0 } else { 0.6 })
        .sum()
}

/// 胶囊布局尺寸的估算（像素，未乘 `--ohm-scale`；量不到实测盒时用）：左右内距 0.4em×2、上下
/// 0.16em×2、1px 边，各格间距 0.25em，宝石至少 1.35em 见方，图标 16px，整枚不超过 max-width 14em。
fn estimate_chip_size(parts: &[(ChipPart, String)], font_px: f64) -> (f64, f64) {
    let mut w = 0.8 * font_px + 2.0;
    let mut content = font_px;
    for (i, (kind, text)) in parts.iter().enumerate() {
        if i > 0 {
            w += 0.25 * font_px;
        }
        match kind {
            ChipPart::Gem => {
                w += (1.35 * font_px).max((text_em(text) + 0.4) * font_px);
                content = content.max(1.35 * font_px);
            }
            ChipPart::Art => {
                w += 24.0;
                content = content.max(24.0);
            }
            ChipPart::ArtMini => {
                w += 16.0;
                content = content.max(16.0);
            }
            ChipPart::Icon => {
                w += OHM_ICON_PX;
                content = content.max(OHM_ICON_PX);
            }
            ChipPart::Buff => {
                w += OHM_ICON_PX + 0.12 * font_px + text_em(text) * font_px;
                content = content.max(OHM_ICON_PX);
            }
            ChipPart::Text => w += text_em(text) * font_px,
        }
    }
    (w.min(14.0 * font_px + 2.0), content + 0.32 * font_px + 2.0)
}

/// 「悬浮层大小」的有效值（非有限或不大于 0 时取 1）。
fn pos_or_one(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        1.0
    }
}

/// 由每枚胶囊的布局尺寸算错排：换算成屏上矩形（以中心为原点乘 `scale`），按扇形表落位，
/// 交给 `opp_hand_marker_drops`。`sizes` 的下标 = 手牌数组下标，张数取 `sizes.len()`。
fn chip_layout(sizes: &[(f64, f64)], inner_h: f64, scale: f64) -> ChipLayout {
    let n = sizes.len();
    let vh = inner_h.max(1.0) / 100.0;
    let boxes: Vec<OhmChipBox> = sizes
        .iter()
        .enumerate()
        .map(|(i, &(w, h))| {
            let (left_vh, top_vh) = hand_arc_offset_vh(n, i);
            OhmChipBox {
                cx: left_vh * vh,
                top: top_vh * vh + (h * (1.0 - scale)) / 2.0,
                w: w * scale,
                h: h * scale,
            }
        })
        .collect();
    let row_step = boxes.iter().map(|b| b.h).fold(f64::NEG_INFINITY, f64::max) + 2.0;
    ChipLayout {
        drops: opp_hand_marker_drops(&boxes, row_step, MAX_DROP),
        row_step,
    }
}

/// 下移排数 → `margin-top`（0 排不写，其余按排数 × `row_step` 取整成像素；`margin` 平移布局盒，屏上正好下移同样的像素）。
fn drop_margin(d: u32, row_step: f64) -> Option<String> {
    (d > 0).then(|| px(js_round(f64::from(d) * row_step)))
}

/// 量宽缓存的「代」：胶囊字号、悬浮层大小（`--ohm-scale` 进字号下限）、样式纪元（样式表落定 / 换语言 / 强制配色开关，
/// `layout::restyle`）、`html` 行内样式（皮肤变量 / 字号倍率）、`html[lang]`（按 `html[lang^='zh']` 换字体栈；纪元
/// 之外再直接比一次，换语言不论经哪条路都作废）。任一变了整表作废。
#[derive(PartialEq)]
struct ChipGen {
    font_px: f64,
    scale: f64,
    settled: u32,
    root_style: String,
    lang: String,
}

/// 缓存条数上限：一代里胶囊种类（回合 × 角标 × 宝石 × 卡名）是几十种，超了整表清掉重来，防无界增长。线性表而不是
/// `HashMap`：条数少，查找是几十次字符串比较，省一份散列表的单态化体积。
const CHIP_CACHE_MAX: usize = 64;

/// 胶囊实测盒的缓存（同一种胶囊只量一次，命中不读 `offsetWidth` / `offsetHeight`、不强制布局）。
#[derive(Default)]
struct ChipSizeCache {
    current: Option<ChipGen>,
    sizes: Vec<(String, (f64, f64))>,
}

impl ChipSizeCache {
    /// 换代：字号 / 缩放 / 样式纪元 / 根样式 / 语言任一变了就清空。
    fn begin(&mut self, next: ChipGen) {
        if self.current.as_ref() != Some(&next) {
            self.sizes.clear();
            self.current = Some(next);
        }
    }

    /// 命中直接给；未命中调 `measure`，量到（正数尺寸）才记——量不到走估算，不进缓存，下一轮照量。
    fn size_of(
        &mut self,
        key: &str,
        measure: impl FnOnce() -> Option<(f64, f64)>,
    ) -> Option<(f64, f64)> {
        if let Some((_, hit)) = self.sizes.iter().find(|(k, _)| k == key) {
            return Some(*hit);
        }
        let got = measure()?;
        if self.sizes.len() >= CHIP_CACHE_MAX {
            self.sizes.clear();
        }
        self.sizes.push((key.to_owned(), got));
        Some(got)
    }
}

thread_local! {
    static CHIP_SIZES: RefCell<ChipSizeCache> = RefCell::new(ChipSizeCache::default());
}

/// 量宽缓存键：一枚胶囊里决定盒子大小的渲染值——根类（去掉错排标记 `lower`：它只配行内 `margin-top`，CSS
/// 里没有按它改盒子的规则）+ 各子节点（回合 / 来源 / 预备 / 宝石 / 卡名 / 增益）的有无与文本。取自 [`chip_row`] 的结果，
/// 与 [`chip_view`] 画的是同一份值：不从 DOM 拼（不逐枚读子节点 class / textContent），也不在 VM 侧另写一遍渲染
/// （不漂移）。穷尽解构 `ChipRow`：加字段编不过，逼着决定它进不进键。
fn size_key(r: &ChipRow) -> String {
    let ChipRow {
        class,
        turn,
        art,
        badge,
        extra_badge,
        cost_delta,
        prepared,
        prepare_discount,
        health_payment,
        temporary,
        gem,
        gem_class: _,
        name,
        buffs,
        sequence_info,
        immolate_turns,
        left: _,
        top: _,
        z: _,
        margin_top: _,
        drop: _,
        card_id: _,
        entity_id: _,
        opening_coin: _,
        possible_pool: _,
        tip_kv: _,
        tip_title: _,
        title: _,
    } = r;
    let mut key = String::new();
    for token in class.split_ascii_whitespace().filter(|t| *t != "lower") {
        key.push_str(token);
        key.push(' ');
    }
    for part in [
        (!turn.is_empty()).then_some(turn.as_str()),
        art.as_ref()
            .map(|(_, _, mini)| if *mini { "m" } else { "1" }),
        *badge,
        *extra_badge,
        cost_delta.as_deref(),
        prepared.then_some(""),
        prepare_discount.as_deref(),
        health_payment.then_some(""),
        temporary.then_some(""),
        gem.as_deref(),
        name.as_deref(),
        buffs.as_deref(),
        sequence_info.as_deref(),
        immolate_turns.as_deref(),
    ] {
        key.push('\u{1}');
        if let Some(text) = part {
            key.push('\u{2}');
            key.push_str(text);
        }
    }
    key
}

/// 逐枚胶囊的量宽键（错排的触发面里「胶囊内容」那一项）：只有某枚胶囊的盒子输入真变了（张数、回合文案、宝石、卡名、
/// 角标、已知 / 久持）才通知；回合数、悬停提示、候选池这类 VM 字段变了不通知（订阅整份 VM 的话，任一字段变
/// 都要排一轮 rAF 重量）。用对应手牌与宿主胶囊共同计算可见文字，费用或币名改变时也要重新量宽。
fn size_keys(ctx: OverlayCtx, vm: Memo<Option<OppHandMarkersVM>>) -> Memo<Vec<String>> {
    let tr = ctx.tr;
    crate::state::memo(move |_| {
        let streamer = ctx
            .frame
            .settings
            .with(|s| s.as_ref().is_some_and(|s| s.streamer_mode));
        ctx.frame.lang.with(|lang| {
            vm.with(|v| {
                let compact = v.as_ref().is_some_and(|v| v.compact);
                let chips = v.as_ref().map(|v| v.chips.as_slice()).unwrap_or_default();
                let n = chips.len();
                ctx.frame.opp.with(|opp| {
                    chips
                        .iter()
                        .enumerate()
                        .map(|(ix, chip)| {
                            let slot = Slot { ix, n, drop: None };
                            let card = opp.as_ref().and_then(|opp| opp.hand.get(ix));
                            size_key(&chip_box_row_mode(
                                tr, lang, slot, chip, card, compact, streamer,
                            ))
                        })
                        .collect::<Vec<_>>()
                })
            })
        })
    })
}

/// 一枚胶囊的实测盒：在浏览器里量 `offsetWidth` / `offsetHeight`（强制布局；不含 `--ohm-scale` 的 transform），量不到
/// （还没排版）时 `None`。只在 [`chip_sizes`] 缓存未命中时调。
fn chip_size(chip: &web_sys::Element) -> Option<(f64, f64)> {
    let html = chip.dyn_ref::<web_sys::HtmlElement>()?;
    let (w, h) = (html.offset_width(), html.offset_height());
    (w > 0 && h > 0).then_some((f64::from(w), f64::from(h)))
}

/// 量不到时读子节点按盒模型估（[`estimate_chip_size`]）。
fn chip_estimate(chip: &web_sys::Element, font_px: f64) -> (f64, f64) {
    let mut parts = Vec::new();
    let mut next = chip.first_element_child();
    while let Some(el) = next {
        let text = el.text_content().unwrap_or_default();
        parts.push((part_kind(&el.class_name()), text));
        next = el.next_element_sibling();
    }
    estimate_chip_size(&parts, font_px)
}

/// 一轮量宽：先按 `generation` 换代（字号 / 缩放 / 样式纪元 / 根样式 / 语言任一变了整表作废），再按键表与节点同序逐枚取——同一种胶囊
/// （[`size_key`]）本代量过就用缓存、不碰 DOM，未命中才 `read`，读不到的交 `estimate`。节点比键少时按短的一边。
fn chip_sizes<N>(
    cache: &mut ChipSizeCache,
    generation: ChipGen,
    keys: &[String],
    nodes: impl IntoIterator<Item = N>,
    read: impl Fn(&N) -> Option<(f64, f64)>,
    estimate: impl Fn(&N) -> (f64, f64),
) -> Vec<(f64, f64)> {
    cache.begin(generation);
    keys.iter()
        .zip(nodes)
        .map(|(key, node)| {
            cache
                .size_of(key, || read(&node))
                .unwrap_or_else(|| estimate(&node))
        })
        .collect()
}

/// 量全部胶囊、算错排（先读后写，读完才交回结果）。节点没挂上 / 首帧前没有设置时 `None`。键表与 DOM 同序（按下标的
/// `<For>`）；rAF 时帧应用的渲染微任务早已落地，两边张数一致，万一对不上按短的一边量。
fn measure_layout(
    ctx: OverlayCtx,
    keys: Memo<Vec<String>>,
    vp: Memo<Viewport>,
    chips: NodeRef<leptos::html::Div>,
) -> Option<ChipLayout> {
    let host = chips.try_get_untracked().flatten()?;
    let inner_h = vp.try_get_untracked()?.h;
    let (font_scale, user_scale) = ctx
        .frame
        .settings
        .try_with_untracked(|s| s.as_ref().map(chip_sizing))
        .flatten()?;
    let scale = pos_or_one(user_scale);
    let font_px = opp_hand_marker_font_px(inner_h, font_scale, scale);
    let root = web_sys::window()
        .and_then(|w| w.document())
        .and_then(|d| d.document_element());
    let root_attr = |name: &str| {
        root.as_ref()
            .and_then(|el| el.get_attribute(name))
            .unwrap_or_default()
    };
    let generation = ChipGen {
        font_px,
        scale,
        settled: settled_epoch(),
        root_style: root_attr("style"),
        lang: root_attr("lang"),
    };
    let nodes = std::iter::successors(
        host.first_element_child(),
        web_sys::Element::next_element_sibling,
    );
    let sizes = keys.try_with_untracked(|keys| {
        CHIP_SIZES.with_borrow_mut(|cache| {
            chip_sizes(cache, generation, keys, nodes, chip_size, |chip| {
                chip_estimate(chip, font_px)
            })
        })
    })?;
    (!sizes.is_empty()).then(|| chip_layout(&sizes, inner_h, scale))
}

/// 错排用到的两项设置 `(字号倍率, 悬浮层大小)`：错排重量只跟它们（[`install_relayout`] 的 `sizing`），量宽也按它们算
/// 字号（[`measure_layout`]）。拖拽回显、预览、锁定这类别的设置变了值不变，不多量一轮。
fn chip_sizing(s: &OvlSettings) -> (f64, f64) {
    (s.overlay_font_scale, s.overlay_scale)
}

/// 错排的触发面（会改变胶囊尺寸 / 落位的那几项）：胶囊内容（逐枚量宽键 [`size_keys`]，含字典 / 语言对回合
/// 文案的影响）、客户区、字号倍率 / 悬浮层大小、样式纪元（样式表落定 / 换语言 / 强制配色开关）。任一变化就排一次 `request_animation_frame`（同一时刻
/// 至多一个；经 [`on_frame`] 与落位 / 采样同一个回调），在回调里量、写回 [`ChipLayout`]。层收起时清空。
fn install_relayout(
    ctx: OverlayCtx,
    keys: Memo<Vec<String>>,
    vp: Memo<Viewport>,
    chips: NodeRef<leptos::html::Div>,
    layout: RwSignal<ChipLayout>,
) {
    let queued = Rc::new(Cell::new(false));
    // 只跟会改胶囊尺寸的两项设置（订阅整份 settings 时拖拽回显等任一设置变化都多量一轮）
    let sizing =
        crate::state::memo(move |_| ctx.frame.settings.with(|s| s.as_ref().map(chip_sizing)));
    crate::state::fx(move |_| {
        let n = keys.with(Vec::len);
        crate::state::track_value(&vp);
        crate::state::track_value(&sizing);
        // 样式环境换代后重排一次（胶囊尺寸按文本量：样式表落定前量的是 UA 缺省样式；换语言换字体栈、强制配色
        // 改边框宽时文本不变、键不变，只能靠纪元）
        track_settled();
        if n == 0 {
            if layout.with_untracked(|l| !l.drops.is_empty()) {
                layout.set(ChipLayout::default());
            }
            return;
        }
        if queued.replace(true) {
            return;
        }
        let queued = Rc::clone(&queued);
        on_frame(move || {
            queued.set(false);
            let Some(next) = measure_layout(ctx, keys, vp, chips) else {
                return;
            };
            if layout.try_with_untracked(|l| *l != next).unwrap_or(false) {
                let _unset = layout.try_set(next);
            }
        });
    });
}

/* ───────────────────────── 胶囊 ───────────────────────── */

/// 胶囊在扇形里的位置：手牌下标、张数、错排结果（`(下移排数, 每排像素)`；还没量过为 `None`）。
#[derive(Clone, Copy, Debug, PartialEq)]
struct Slot {
    ix: usize,
    n: usize,
    drop: Option<(u32, f64)>,
}

/// 一枚胶囊渲染出的全部属性 / 文本（胶囊级 Memo 的值：相等就不碰 DOM，变了按值原位修补）。
#[derive(Clone, Debug, PartialEq)]
struct ChipRow {
    /// `ohm-chip` + `known` / `aged` / `lower`
    class: String,
    left: String,
    top: String,
    /// `--ohm-z`：中间的牌叠在上层（写自定义属性，内联 z-index 会压死 `.ohm-chip:hover` 的抬层）
    z: String,
    margin_top: Option<String>,
    /// `data-drop`
    drop: Option<String>,
    /// 联动锚点：身份已知用本体，未知生成牌用创建者
    card_id: Option<String>,
    entity_id: Option<String>,
    opening_coin: bool,
    possible_pool: bool,
    tip_kv: Option<String>,
    tip_title: Option<String>,
    /// 原生 `title`（键值表的降级说明）
    title: Option<String>,
    turn: String,
    /// 圆形卡图头像 `(card_id, is_creator_or_drawer, mini)`
    art: Option<(String, bool, bool)>,
    /// 来源角标的图标 href
    badge: Option<&'static str>,
    /// 复合状态副角标（如衍生牌同时锻造或带黑暗之赐，不再被单槽吞掉）
    extra_badge: Option<&'static str>,
    /// 费用增减徽章（如 `-2` / `+1`）
    cost_delta: Option<String>,
    prepared: bool,
    prepare_discount: Option<String>,
    health_payment: bool,
    temporary: bool,
    gem: Option<String>,
    gem_class: &'static str,
    name: Option<String>,
    buffs: Option<String>,
    sequence_info: Option<String>,
    immolate_turns: Option<String>,
}

/// 胶囊根类：`ohm-chip` + `known` + `aged` + 错排后的 `lower`（`lower` 恒在最末）。
fn chip_class(known: bool, aged: bool, lower: bool) -> String {
    let mut class = String::from("ohm-chip");
    for (on, name) in [(known, " known"), (aged, " aged"), (lower, " lower")] {
        if on {
            class.push_str(name);
        }
    }
    class
}

fn chip_extra_badge(
    primary: Option<OppHandMarkerBadge>,
    card: Option<&OppHandCardVM>,
) -> Option<&'static str> {
    let c = card?;
    match primary? {
        OppHandMarkerBadge::Forged => {
            if c.gift == Some(true) {
                Some("#i-gift")
            } else if c.source_kind == OppHandSource::Created {
                Some("#i-sparkle")
            } else {
                None
            }
        }
        OppHandMarkerBadge::Gift if c.source_kind == OppHandSource::Created => Some("#i-sparkle"),
        _ => None,
    }
}

fn chip_total_delta(card: Option<&OppHandCardVM>) -> i64 {
    card.map_or(0, |c| {
        c.cost_delta.unwrap_or(0) - c.prepare_discount.unwrap_or(0)
    })
}

fn chip_cost_delta(
    compact: bool,
    chip: &OppHandMarkerChipVM,
    card: Option<&OppHandCardVM>,
) -> Option<String> {
    let shown_prep = chip
        .prepare_discount
        .filter(|&d| d > 0 && chip.prepared == Some(true))
        .unwrap_or(0);
    let residual = chip_total_delta(card) + shown_prep;
    if residual == 0 || (compact && chip.cost.is_some()) {
        return None;
    }
    if residual < 0 {
        Some(residual.to_string())
    } else {
        Some(format!("+{residual}"))
    }
}

fn chip_art(
    compact: bool,
    streamer: bool,
    card: Option<&OppHandCardVM>,
) -> Option<(String, bool, bool)> {
    if streamer {
        return None;
    }
    let c = card?;
    if let Some(id) = c.card_id.as_deref().filter(|s| !s.is_empty()) {
        return Some((id.to_owned(), false, compact));
    }
    c.shifting_source_card_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .or_else(|| c.creator_card_id.as_deref().filter(|s| !s.is_empty()))
        .or_else(|| c.drawer_card_id.as_deref().filter(|s| !s.is_empty()))
        .map(|id| (id.to_owned(), true, compact))
}

/// 联动锚点：本体 id 缺省时取创建者 id；本体 id 是空串时不算，也不回退到创建者。
fn pop_anchor_id(c: &OppHandCardVM) -> Option<String> {
    c.pool_anchor_id()
        .filter(|id| !id.is_empty())
        .map(str::to_owned)
}

/// 候选池锚点：宿主允许实时查询、未知生成牌有创建者，或帧已带候选列表时挂 `data-possible-pool`。
/// 候选本身不进 DOM，联动描边按 `data-entity-id` 回查当前帧。
fn possible_pool(c: &OppHandCardVM) -> bool {
    let unknown_created = c.live_creator_pool != Some(false)
        && c.icebelt_draw.is_none()
        && c.known_card_type.is_none()
        && c.known_rarity.is_none()
        && c.card_id.as_deref().is_none_or(str::is_empty)
        && c.creator_card_id
            .as_deref()
            .is_some_and(|id| !id.is_empty());
    c.live_creator_pool == Some(true)
        || c.selected_dark_gifts
            .as_ref()
            .is_some_and(|g| !g.is_empty())
        || c.unchosen_options
            .as_ref()
            .is_some_and(|cards| !cards.is_empty())
        || unknown_created
        || c.possible_cards.as_deref().is_some_and(|l| !l.is_empty())
}

/// 具名生成池的名字（`pool.<key>`，表里没有的池退回原始键名）。
fn pool_key_label(tr: Tr, key: &str) -> String {
    let full = format!("pool.{key}");
    let text = tr.get(&full);
    if text == full {
        key.to_owned()
    } else {
        text
    }
}

/// 胶囊的悬停键值表（锁定穿透时按住 Alt 由坐标唤出）。行序：来源 → 入手回合 → 生成者 → 抽牌来源 →
/// 在手 → 增益 → 预备 → 生成池 → 候选 N → 机制标记（标签同对手面板行提示的「标记」）→ 拼装说明。
///
/// 「在手」行：宿主 `turnsInHand` 已是游戏回合（见契约字段注释），这里原样写（不折半）。
///
/// 「入手回合」行读宿主 `OppHandMarkerChipVM.round`（与胶囊左端「T N」同一判定，调度期缺省），不从胶囊文案的变量里抠。
fn chip_tip_rows(tr: Tr, c: &OppHandCardVM, chip: &OppHandMarkerChipVM) -> Vec<(String, String)> {
    let mut rows = vec![(
        tr.get("overlay.oppHandSource"),
        tr.get(if c.opening_coin == Some(true) {
            "overlay.oppHandCoinSource"
        } else {
            source_key(c.source_kind)
        }),
    )];
    if let Some(round) = chip.round {
        let n = round.to_string();
        rows.push((
            tr.get("overlay.oppHandEntered"),
            tr.fmt("overlay.turn", &[("n", n.as_str())]),
        ));
    }
    if let Some(turns) = chip.immolate_turns.or(c.immolate_turns) {
        let n = turns.to_string();
        rows.push((
            tr.get("overlay.handImmolateTitle"),
            tr.fmt("overlay.handImmolate", &[("n", n.as_str())]),
        ));
    }
    let creator = c
        .creator_name
        .as_deref()
        .or(c.creator_card_id.as_deref())
        .filter(|s| !s.is_empty());
    if let Some(name) = creator {
        rows.push(crate::overlay::opp::hand_creator_tip(tr, c, name));
    }
    rows.extend(hand_drawer_tip(tr, c));
    crate::overlay::opp::hand_effect_tips(tr, c, &mut rows);
    if let Some(rarity) = crate::overlay::opp::hand_rarity_label(tr, c) {
        rows.push((tr.get("builder.rarity"), rarity));
    }
    rows.extend(crate::overlay::opp::hand_cost_tip(tr, c));
    rows.extend(crate::overlay::opp::hand_generation_stats_tip(tr, c));
    if c.health_payment == Some(true) {
        rows.push((
            tr.get("overlay.oppHandPayment"),
            tr.get("overlay.oppHandHealthPayment"),
        ));
    }
    if c.temporary == Some(true) {
        rows.push((
            tr.get("overlay.handTemporary"),
            tr.get("overlay.handTemporaryExpiry"),
        ));
    }
    if let Some(held) = c.turns_in_hand.filter(|&n| n > 0) {
        rows.push((
            tr.get("overlay.oppHandHeld"),
            tr.fmt("overlay.turn", &[("n", &held.to_string())]),
        ));
    }
    crate::overlay::opp::hand_buff_tips(tr, c, &mut rows);
    if c.dredged == Some(true) {
        rows.push((
            tr.get("overlay.oppHandDredged"),
            tr.get("overlay.deckKnown.dredge"),
        ));
    }
    if let Some(seq) = c
        .sequence_info
        .as_deref()
        .or(chip.sequence_info.as_deref())
        .filter(|s| !s.is_empty())
    {
        rows.push((tr.get("overlay.oppHandSeq"), seq.to_owned()));
    }
    if c.prepared == Some(true) {
        rows.push((
            tr.get("legend.mark.prepared"),
            c.prepare_discount.map_or_else(
                || tr.get("overlay.oppHandPrepared"),
                |amount| {
                    tr.fmt(
                        "overlay.oppHandPreparedDiscount",
                        &[("n", &amount.to_string())],
                    )
                },
            ),
        ));
    }
    if let Some(key) = c.pool_key.as_deref().filter(|k| !k.is_empty()) {
        rows.push((tr.get("pop.possiblePool"), pool_key_label(tr, key)));
    }
    if let Some(list) = c.possible_cards.as_deref().filter(|l| !l.is_empty()) {
        let n = i64::try_from(list.len()).unwrap_or(i64::MAX);
        rows.push((
            String::new(),
            tr.fmt_plural("overlay.possibleCount", n, &[]),
        ));
    }
    let markers = tr.mechanic_labels(c.markers.as_deref().unwrap_or_default());
    if !markers.is_empty() {
        rows.push((tr.get("overlay.oppHandMarkers"), markers.join(" · ")));
    }
    tr.assemble_tip(&mut rows, c.assemble.as_ref());
    rows
}

/// 键值表 → `data-tip-kv` / `data-tip-title` / 原生 `title`。身份未知时不写标题
/// （不写「身份未知」），键值表照常。
fn chip_tip(
    tr: Tr,
    c: &OppHandCardVM,
    chip: &OppHandMarkerChipVM,
) -> (Option<String>, Option<String>, Option<String>) {
    let rows = chip_tip_rows(tr, c, chip);
    let title = c.name.clone().unwrap_or_default();
    let (kv_json, native) = crate::pages::tip_kv_attrs(&rows)
        .map_or((Some("[]".to_owned()), Some(String::new())), |(j, n)| {
            (Some(j), Some(n))
        });
    (kv_json, (!title.is_empty()).then_some(title), native)
}

/// 一枚胶囊的全部渲染值（内容 + 扇形落位 + 错排）。
/// `card` = `opp.hand[ix]`（宿主两份数组同下标；缺了就只画胶囊本身，不挂锚点与提示）。
#[cfg(test)]
fn chip_row(
    tr: Tr,
    lang: &str,
    slot: Slot,
    chip: &OppHandMarkerChipVM,
    card: Option<&OppHandCardVM>,
) -> ChipRow {
    chip_row_mode(tr, lang, slot, chip, card, slot.n >= 7, false)
}

fn chip_row_mode(
    tr: Tr,
    lang: &str,
    slot: Slot,
    chip: &OppHandMarkerChipVM,
    card: Option<&OppHandCardVM>,
    compact: bool,
    streamer: bool,
) -> ChipRow {
    let mut row = chip_box_row_mode(tr, lang, slot, chip, card, compact, streamer);
    if let Some(card) = card {
        (row.tip_kv, row.tip_title, row.title) = chip_tip(tr, card, chip);
    }
    row
}

fn chip_box_row_mode(
    tr: Tr,
    lang: &str,
    slot: Slot,
    chip: &OppHandMarkerChipVM,
    card: Option<&OppHandCardVM>,
    compact: bool,
    streamer: bool,
) -> ChipRow {
    let (left_vh, top_vh) = hand_arc_offset_vh(slot.n, slot.ix);
    let drop = slot.drop.map(|(d, _)| d);
    let opening_coin = card.is_some_and(|c| c.opening_coin == Some(true));
    let coin = opening_coin || card.is_some_and(|c| c.coin == Some(true));
    let total_delta = chip_total_delta(card);
    let gem_class = if total_delta < 0 {
        "ohm-gem cost-down"
    } else if total_delta > 0 {
        "ohm-gem cost-up"
    } else {
        "ohm-gem"
    };
    let prep_disc = chip
        .prepare_discount
        .filter(|&d| d > 0 && chip.prepared == Some(true))
        .map(|d| format!("-{d}"));
    ChipRow {
        class: chip_class(
            chip.cost.is_some() || coin,
            chip.aged == Some(true),
            drop.is_some_and(|d| d > 0),
        ),
        left: format!("calc(50% + {}vh)", js_num(left_vh)),
        top: format!("{}vh", js_num(top_vh)),
        z: (1 + slot.ix.min(slot.n.saturating_sub(slot.ix + 1))).to_string(),
        margin_top: slot.drop.and_then(|(d, step)| drop_margin(d, step)),
        drop: drop.map(|d| d.to_string()),
        card_id: card.and_then(pop_anchor_id),
        entity_id: card.map(|c| c.entity_id).map(|id| id.to_string()),
        opening_coin,
        possible_pool: card.is_some_and(possible_pool),
        tip_kv: None,
        tip_title: None,
        title: None,
        // 幸运币胶囊留卡名。生成的币仍在提示里显示入手回合。
        turn: if coin {
            String::new()
        } else {
            ui_text::render(tr, &chip.turn, lang)
        },
        art: chip_art(compact, streamer, card),
        badge: chip.badge.map(badge_icon),
        extra_badge: chip_extra_badge(chip.badge, card),
        cost_delta: chip_cost_delta(compact, chip, card),
        prepared: chip.prepared == Some(true),
        prepare_discount: prep_disc,
        health_payment: chip.health_payment == Some(true),
        temporary: chip.temporary == Some(true),
        gem: chip
            .cost
            .map(|c| c.to_string())
            .or_else(|| coin.then(|| "0".to_owned()))
            .or_else(|| card.and_then(|card| crate::overlay::opp::hidden_hand_cost(tr, card))),
        gem_class,
        name: chip
            .name
            .clone()
            .or_else(|| coin.then(|| tr.get("overlay.oppHandCoin")))
            .or_else(|| card.and_then(|c| crate::overlay::opp::unknown_hand_card_name(tr, c))),
        buffs: chip.buffs.map(|b| b.to_string()),
        sequence_info: chip.sequence_info.clone(),
        immolate_turns: chip
            .immolate_turns
            .map(|n| tr.fmt("overlay.handImmolateShort", &[("n", &n.to_string())])),
    }
}

/// 第 `ix` 枚胶囊：胶囊级 Memo 合本张的宿主胶囊、`opp.hand[ix]`、张数与错排结果，值没变就不碰 DOM。
///
/// `card` / `chip` 在借用上比较（[`memo_step`]）：别的牌 / 对手面板别处变了不克隆、不通知。
fn marker_chip(
    ix: usize,
    count: Memo<usize>,
    vm: Memo<Option<OppHandMarkersVM>>,
    layout: RwSignal<ChipLayout>,
) -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    // 只在本张变了时通知：对手面板其余字段（已打出、推测…）变了也不牵动胶囊
    let card = crate::state::memo_owning(move |prev: Option<Option<OppHandCardVM>>| {
        ctx.frame
            .opp
            .with(|o| memo_step(prev, o.as_ref().and_then(|o| o.hand.get(ix))))
    });
    let chip = crate::state::memo_owning(move |prev: Option<Option<OppHandMarkerChipVM>>| {
        vm.with(|v| memo_step(prev, v.as_ref().and_then(|v| v.chips.get(ix))))
    });
    let compact = crate::state::memo(move |_| vm.with(|v| v.as_ref().is_some_and(|v| v.compact)));
    let row = crate::state::memo(move |_| {
        let slot = Slot {
            ix,
            n: count.get(),
            drop: layout.with(|l| l.drops.get(ix).map(|&d| (d, l.row_step))),
        };
        let is_compact = compact.get();
        let streamer = ctx
            .frame
            .settings
            .with(|s| s.as_ref().is_some_and(|s| s.streamer_mode));
        ctx.frame.lang.with(|lang| {
            card.with(|c| {
                chip.with(|ch| {
                    ch.as_ref().map(|ch| {
                        chip_row_mode(tr, lang, slot, ch, c.as_ref(), is_compact, streamer)
                    })
                })
            })
        })
    });
    let chip_ref = NodeRef::<leptos::html::Div>::new();
    crate::state::fx(move |prev_body: Option<String>| {
        let Some(el) = chip_ref.get() else {
            return String::new();
        };
        let Some(r) = row.get() else {
            return String::new();
        };
        let next_body = format!(
            "{}|{}|{}",
            size_key(&r),
            r.gem_class,
            r.art
                .as_ref()
                .map(|(id, c, m)| format!("{id}:{c}:{m}"))
                .unwrap_or_default()
        );
        sync_chip_dom(&el, &r, prev_body.as_deref() != Some(next_body.as_str()));
        next_body
    });
    view! {
        <div
            data-card-side="opp"
            data-opp-hand="1"
            tabindex="0"
            role="button"
            aria-controls="hm-pool-tooltip"
            aria-expanded="false"
            node_ref=chip_ref
        ></div>
    }
}

#[inline(never)]
fn sync_opt_attr(el: &web_sys::Element, name: &str, val: Option<&str>) {
    match val {
        Some(v) => {
            let _ = el.set_attribute(name, v);
        }
        None => {
            let _ = el.remove_attribute(name);
        }
    }
}

#[inline(never)]
fn append_ohm_icon(doc: &web_sys::Document, parent: &web_sys::Element, cls: &str, href: &str) {
    if let Some(sp) = dom_el(doc, "span", cls) {
        if let Some(svg) = dom_svg_use(doc, "ic", href) {
            let _ = sp.append_child(&svg);
        }
        let _ = parent.append_child(&sp);
    }
}

/// 一枚胶囊的命令式 DOM 同步：属性与几何每次按值写，子节点只在内容键变化时重建。
#[inline(never)]
fn sync_chip_dom(el: &web_sys::HtmlElement, r: &ChipRow, rebuild_children: bool) {
    el.set_class_name(&r.class);
    let st = el.style();
    let _ = st.set_property("left", &r.left);
    let _ = st.set_property("top", &r.top);
    let _ = st.set_property("--ohm-z", &r.z);
    match &r.margin_top {
        Some(m) => {
            let _ = st.set_property("margin-top", m);
        }
        None => {
            let _ = st.remove_property("margin-top");
        }
    }
    let node: &web_sys::Element = el;
    sync_opt_attr(node, "data-card-id", r.card_id.as_deref());
    sync_opt_attr(node, "data-entity-id", r.entity_id.as_deref());
    sync_opt_attr(node, "data-opening-coin", r.opening_coin.then_some("1"));
    sync_opt_attr(node, "data-possible-pool", r.possible_pool.then_some("1"));
    sync_opt_attr(node, "data-tip-kv", r.tip_kv.as_deref());
    sync_opt_attr(node, "data-tip-title", r.tip_title.as_deref());
    sync_opt_attr(node, "title", r.title.as_deref());
    sync_opt_attr(node, "data-drop", r.drop.as_deref());

    if !rebuild_children {
        return;
    }
    node.set_text_content(None);
    let Some(doc) = node.owner_document() else {
        return;
    };
    if !r.turn.is_empty() {
        if let Some(t) = dom_text(&doc, "span", "ohm-turn", &r.turn) {
            let _ = node.append_child(&t);
        }
    }
    if let Some((url, is_creator, mini)) = r
        .art
        .as_ref()
        .and_then(|(id, c, m)| Some((card_art_tile_url(id)?, *c, *m)))
    {
        let cls = match (is_creator, mini) {
            (true, true) => "ohm-art creator mini",
            (true, false) => "ohm-art creator",
            (false, true) => "ohm-art mini",
            (false, false) => "ohm-art",
        };
        if let Some(img) = dom_el(&doc, "img", cls) {
            let _ = img.set_attribute("src", &url);
            let _ = img.set_attribute("alt", "");
            let _ = img.set_attribute("aria-hidden", "true");
            let _ = node.append_child(&img);
        }
    }
    if let Some(href) = r.badge {
        append_ohm_icon(&doc, node, "ohm-src", href);
    }
    if let Some(href) = r.extra_badge {
        append_ohm_icon(&doc, node, "ohm-src", href);
    }
    if let Some(d) = &r.cost_delta {
        let cls = if d.starts_with('-') {
            "ohm-delta down"
        } else {
            "ohm-delta up"
        };
        if let Some(sp) = dom_text(&doc, "span", cls, d) {
            let _ = node.append_child(&sp);
        }
    }
    if r.prepared {
        if let Some(disc) = r.prepare_discount.as_deref() {
            if let Some(sp) = dom_el(&doc, "span", "ohm-src ohm-prep has-num") {
                if let Some(svg) = dom_svg_use(&doc, "ic", PREPARED_ICON) {
                    let _ = sp.append_child(&svg);
                }
                if let Some(txt) = dom_text(&doc, "span", "", disc) {
                    let _ = sp.append_child(&txt);
                }
                let _ = node.append_child(&sp);
            }
        } else {
            append_ohm_icon(&doc, node, "ohm-src ohm-prep", PREPARED_ICON);
        }
    }
    if r.health_payment {
        append_ohm_icon(&doc, node, "ohm-src ohm-health-payment", "#i-heart-f");
    }
    if r.temporary {
        append_ohm_icon(&doc, node, "ohm-src ohm-temporary", "#i-timer");
    }
    if let Some(imm) = &r.immolate_turns {
        if let Some(sp) = dom_text(&doc, "span", "ohm-immolate", imm) {
            let _ = node.append_child(&sp);
        }
    }
    if let Some(g) = &r.gem {
        if let Some(sp) = dom_text(&doc, "span", r.gem_class, g) {
            let _ = node.append_child(&sp);
        }
    }
    if let Some(n) = &r.name {
        if let Some(sp) = dom_text(&doc, "span", "ohm-name", n) {
            let _ = node.append_child(&sp);
        }
    }
    if let Some(b) = &r.buffs {
        if let Some(sp) = dom_el(&doc, "span", "ohm-buff") {
            if let Some(svg) = dom_svg_use(&doc, "ic", BUFF_ICON) {
                let _ = sp.append_child(&svg);
            }
            if let Some(txt) = dom_text(&doc, "span", "", b) {
                let _ = sp.append_child(&txt);
            }
            let _ = node.append_child(&sp);
        }
    }
    if let Some(seq) = &r.sequence_info {
        if let Some(sp) = dom_text(&doc, "span", "ohm-seq", seq) {
            let _ = node.append_child(&sp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::tr_with;
    use hm_contract::types::{CardBuffVM, OppHandOrigin, PossibleCardVM, TrackedMechanic, UiText};

    fn tr_zh() -> Tr {
        tr_with(&[
            ("overlay.oppHandMarkMull", "M"),
            ("overlay.oppHandMarkTurn", "T{n}"),
            ("overlay.oppHandSource", "来源"),
            ("overlay.oppHandStart", "起手"),
            ("overlay.oppHandDrawn", "抽到"),
            ("legend.mark.created", "生成"),
            ("legend.mark.stolen", "偷取"),
            ("overlay.oppHandEntered", "入手回合"),
            ("overlay.turn", "回合 {n}"),
            ("overlay.createdBy", "由 {name} 生成"),
            ("overlay.drawnBy", "由 {name} 抽到"),
            ("overlay.oppHandHeld", "在手"),
            ("legend.mark.buffed", "已强化"),
            ("legend.mark.prepared", "已预备"),
            ("overlay.oppHandPrepared", "下回合减费"),
            ("pop.possiblePool", "候选"),
            ("overlay.possibleCount", "候选 {n}"),
            ("overlay.oppHandMarkers", "标记"),
            ("marker.SECRET", "奥"),
            ("marker.TAUNT", "嘲"),
            ("pool.CONCOCTIONS", "药剂"),
        ])
    }

    fn mull() -> UiText {
        UiText::key("overlay.oppHandMarkMull")
    }

    /// 第 `n` 回合入手的胶囊（宿主 `marker_turn` / `marker_round` 同一判定：文案「T n」+ `round`）。
    fn entered(n: i64) -> OppHandMarkerChipVM {
        OppHandMarkerChipVM {
            turn: UiText::with_vars(
                "overlay.oppHandMarkTurn",
                [("n", UiText::raw(n.to_string()))],
            ),
            round: Some(n),
            ..OppHandMarkerChipVM::default()
        }
    }

    fn card(turn: i64, origin: OppHandOrigin) -> OppHandCardVM {
        OppHandCardVM {
            turn,
            origin,
            source_kind: match origin {
                OppHandOrigin::Start => OppHandSource::Start,
                OppHandOrigin::Drawn => OppHandSource::Drawn,
                OppHandOrigin::Created => OppHandSource::Created,
            },
            ..OppHandCardVM::default()
        }
    }

    /// 5 张样例手牌（起手已知 / 抽到已知 / 生成带候选池 / 偷走的 / 无 pos 且久持），
    /// 胶囊 VM 是宿主对它们的产出（`hm_core::overlay_stage` `chips_match_the_dom_contract` 锁 VM 本身）。
    fn ts_hand() -> Vec<(OppHandCardVM, OppHandMarkerChipVM)> {
        let mut a = card(0, OppHandOrigin::Start);
        a.pos = Some(1);
        a.card_id = Some("A".to_owned());
        a.name = Some("火球术".to_owned());
        a.cost = Some(4);
        let mut b = card(5, OppHandOrigin::Drawn);
        b.pos = Some(2);
        b.card_id = Some("B".to_owned());
        b.name = Some("暴风城勇士".to_owned());
        b.cost = Some(7);
        let mut c = card(7, OppHandOrigin::Created);
        c.pos = Some(3);
        c.creator_card_id = Some("CRE".to_owned());
        c.creator_name = Some("砰砰博士".to_owned());
        c.possible_cards = Some(vec![
            PossibleCardVM {
                card_id: "P1".to_owned(),
                name: "导弹".to_owned(),
                cost: 5,
                ..PossibleCardVM::default()
            },
            PossibleCardVM {
                card_id: "P2".to_owned(),
                name: "爆弹".to_owned(),
                cost: 5,
                ..PossibleCardVM::default()
            },
        ]);
        let mut d = card(9, OppHandOrigin::Drawn);
        d.pos = Some(4);
        d.stolen = Some(true);
        d.source_kind = OppHandSource::Stolen;
        d.card_id = Some("D".to_owned());
        d.name = Some("奥术飞弹".to_owned());
        d.cost = Some(1);
        let mut e = card(3, OppHandOrigin::Drawn);
        e.turns_in_hand = Some(6);
        e.buffs = Some(vec![CardBuffVM {
            card_id: "BF".to_owned(),
            name: "强化".to_owned(),
        }]);
        let chips = [
            OppHandMarkerChipVM {
                turn: mull(),
                cost: Some(4),
                name: Some("火球术".to_owned()),
                ..OppHandMarkerChipVM::default()
            },
            OppHandMarkerChipVM {
                cost: Some(7),
                name: Some("暴风城勇…".to_owned()),
                ..entered(3)
            },
            OppHandMarkerChipVM {
                badge: Some(OppHandMarkerBadge::Created),
                ..entered(4)
            },
            OppHandMarkerChipVM {
                badge: Some(OppHandMarkerBadge::Stolen),
                cost: Some(1),
                name: Some("奥术飞弹".to_owned()),
                ..entered(5)
            },
            OppHandMarkerChipVM {
                buffs: Some(1),
                aged: Some(true),
                ..entered(2)
            },
        ];
        [a, b, c, d, e].into_iter().zip(chips).collect()
    }

    fn rows_for(
        hand: &[(OppHandCardVM, OppHandMarkerChipVM)],
        drops: Option<&ChipLayout>,
    ) -> Vec<ChipRow> {
        let tr = tr_zh();
        let n = hand.len();
        hand.iter()
            .enumerate()
            .map(|(ix, (c, ch))| {
                let drop = drops.and_then(|l| l.drops.get(ix).map(|&d| (d, l.row_step)));
                chip_row(tr, "zh-CN", Slot { ix, n, drop }, ch, Some(c))
            })
            .collect()
    }

    /// 逐张胶囊、扇形落位、dataset 契约（显隐不在这里测，
    /// 穿透白名单见 `geometry` 里锁定矩形选择器去掉三枚拖柄的那条用例）。
    #[test]
    fn chips_follow_the_ts_dom_contract() {
        let hand = ts_hand();
        let rows = rows_for(&hand, None);
        // ① 联动锚点：已知用本体，未知生成牌用创建者，两者皆无则不设（顺序即数组序，不是 pos 序）
        let ids: Vec<Option<&str>> = rows.iter().map(|r| r.card_id.as_deref()).collect();
        assert_eq!(ids, [Some("A"), Some("B"), Some("CRE"), Some("D"), None]);
        // ② 落位与扇形表逐张一致；中间的牌叠在上层（走自定义属性）
        for (i, r) in rows.iter().enumerate() {
            let (l, t) = hand_arc_offset_vh(5, i);
            assert_eq!(
                r.left,
                format!("calc(50% + {}vh)", js_num(l)),
                "第 {i} 张 left"
            );
            assert_eq!(r.top, format!("{}vh", js_num(t)), "第 {i} 张 top");
            assert_eq!(r.z, (1 + i.min(4 - i)).to_string(), "第 {i} 张 --ohm-z");
        }
        assert_eq!(rows[0].left, "calc(50% + -19.8vh)", "n=5 首张 = -99 × 0.2");
        assert_eq!(rows[0].top, "3vh");
        // ③ 胶囊内容
        let [start, known, created, stolen, aged] =
            [&rows[0], &rows[1], &rows[2], &rows[3], &rows[4]];
        assert_eq!(start.turn, "M");
        assert_eq!(known.turn, "T3", "TURN 5 = 第 3 回合（宿主已折算）");
        assert!(known.class.split(' ').any(|c| c == "known"));
        assert_eq!(known.gem.as_deref(), Some("7"));
        assert_eq!(known.name.as_deref(), Some("暴风城勇…"));
        assert_eq!(created.class, "ohm-chip", "未知生成牌不得标成已知");
        assert_eq!(created.badge, Some("#i-sparkle"));
        assert_eq!(stolen.badge, Some("#i-steal"));
        assert_eq!(aged.buffs.as_deref(), Some("1"));
        assert_eq!(aged.class, "ohm-chip aged", "久持（≥4 回合）挂 .aged");
        // ④ 生成牌挂候选池锚点（候选由联动描边按 data-entity-id 回查当前帧）
        assert!(created.possible_pool);
        assert!(!known.possible_pool);
        // 键值表：有来源行；标题是卡名，未知牌不写标题
        let kv: Vec<(String, String)> =
            serde_json::from_str(created.tip_kv.as_deref().unwrap_or("[]")).unwrap_or_default();
        assert!(
            kv.iter().any(|(k, _)| k == "来源"),
            "tooltip 缺来源行：{kv:?}"
        );
        assert_eq!(created.tip_title, None);
        assert_eq!(known.tip_title.as_deref(), Some("暴风城勇士"));
        // 还没量过：不挂 data-drop / margin-top / .lower
        assert!(rows
            .iter()
            .all(|r| r.drop.is_none() && r.margin_top.is_none()));
    }

    /// 胶囊悬停键值表的行序与各行文案。
    #[test]
    fn tip_rows_follow_ts_order() {
        let tr = tr_zh();
        let mut c = card(7, OppHandOrigin::Created);
        c.creator_name = Some("砰砰博士".to_owned());
        c.creator_card_id = Some("CRE".to_owned());
        c.turns_in_hand = Some(3);
        c.drawer_card_id = Some("DRAW".to_owned());
        c.buffs = Some(vec![
            CardBuffVM {
                card_id: "B1".to_owned(),
                name: "激怒".to_owned(),
            },
            CardBuffVM {
                card_id: "B2".to_owned(),
                name: "力量".to_owned(),
            },
        ]);
        c.prepared = Some(true);
        c.pool_key = Some("CONCOCTIONS".to_owned());
        c.possible_cards = Some(vec![PossibleCardVM::default(); 3]);
        c.markers = Some(vec![TrackedMechanic::Secret, TrackedMechanic::Taunt]);
        let chip = entered(4);
        let rows = chip_tip_rows(tr, &c, &chip);
        let expect: Vec<(String, String)> = [
            ("来源", "生成"),
            ("入手回合", "回合 4"),
            ("生成", "由 砰砰博士 生成"),
            ("抽到", "由 DRAW 抽到"),
            ("在手", "回合 3"),
            ("已强化", "激怒 · 力量"),
            ("已预备", "下回合减费"),
            ("候选", "药剂"),
            ("", "候选 3"),
            ("标记", "奥 · 嘲"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        assert_eq!(rows, expect);

        // 候选不截断，计数是完整张数
        c.possible_cards = Some(vec![PossibleCardVM::default(); 17]);
        let rows = chip_tip_rows(tr, &c, &chip);
        assert!(rows.contains(&(String::new(), "候选 17".to_owned())));

        // 调度期胶囊不写「入手回合」；生成者名缺省退到 id；表里没有的池退回原始键名
        let mut plain = card(0, OppHandOrigin::Start);
        plain.creator_card_id = Some("CRE".to_owned());
        plain.pool_key = Some("UNKNOWN_POOL".to_owned());
        let rows = chip_tip_rows(
            tr,
            &plain,
            &OppHandMarkerChipVM {
                turn: mull(),
                ..OppHandMarkerChipVM::default()
            },
        );
        let keys: Vec<&str> = rows.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["来源", "生成", "候选"]);
        assert_eq!(rows[1].1, "由 CRE 生成");
        assert_eq!(rows[2].1, "UNKNOWN_POOL");

        // 标题：卡名空串不挂 data-tip-title；原生 title 是「键 值」逐行
        let mut blank = card(3, OppHandOrigin::Drawn);
        blank.name = Some(String::new());
        let (kv, title, native) = chip_tip(tr, &blank, &entered(2));
        assert_eq!(
            kv.as_deref(),
            Some(r#"[["来源","抽到"],["入手回合","回合 2"]]"#)
        );
        assert_eq!(title, None);
        assert_eq!(native.as_deref(), Some("来源 抽到\n入手回合 回合 2"));
    }

    #[test]
    fn icon_and_source_tables_match_ts() {
        assert_eq!(badge_icon(OppHandMarkerBadge::Stolen), "#i-steal");
        assert_eq!(badge_icon(OppHandMarkerBadge::Forged), "#i-forge");
        assert_eq!(badge_icon(OppHandMarkerBadge::Gift), "#i-gift");
        assert_eq!(badge_icon(OppHandMarkerBadge::Created), "#i-sparkle");
        assert_eq!(source_key(OppHandSource::Start), "overlay.oppHandStart");
        assert_eq!(source_key(OppHandSource::Drawn), "overlay.oppHandDrawn");
        assert_eq!(source_key(OppHandSource::Created), "legend.mark.created");
        assert_eq!(source_key(OppHandSource::Stolen), "legend.mark.stolen");
        assert_eq!(PREPARED_ICON, "#i-bolt");
    }

    #[test]
    fn anchor_and_pool_follow_js_truthiness() {
        let mut c = card(1, OppHandOrigin::Created);
        assert_eq!(pop_anchor_id(&c), None);
        assert!(!possible_pool(&c));
        c.creator_card_id = Some("CRE".to_owned());
        assert_eq!(pop_anchor_id(&c).as_deref(), Some("CRE"));
        assert!(possible_pool(&c), "未知生成牌（有创建者）挂 possible-pool");
        c.known_card_type = Some("WEAPON".into());
        c.live_creator_pool = Some(true);
        assert!(possible_pool(&c), "已知类型的暗牌仍可展开候选");
        c.live_creator_pool = None;
        assert!(!possible_pool(&c));
        c.known_card_type = None;
        // 本体优先、没有才取创建者（`pop_anchor_id`）：本体是空串时取到的就是空串，不设锚点也不回退到创建者
        c.card_id = Some(String::new());
        assert_eq!(pop_anchor_id(&c), None);
        assert!(possible_pool(&c), "空串本体按「没有本体」算");
        c.card_id = Some("X".to_owned());
        assert_eq!(pop_anchor_id(&c).as_deref(), Some("X"));
        assert!(!possible_pool(&c));
        c.possible_cards = Some(vec![PossibleCardVM::default()]);
        assert!(possible_pool(&c), "有候选列表就挂");
    }

    /// 「入手回合」行读宿主 `OppHandMarkerChipVM.round`，不再从胶囊文案 `UiText` 的变量里抠——文案键
    /// 或变量名变了也不丢行；宿主没给 `round`（调度期）不写这一行，哪怕文案里有数字。
    #[test]
    fn entered_row_reads_the_host_round() {
        let tr = tr_zh();
        let c = card(11, OppHandOrigin::Drawn);
        let rows = chip_tip_rows(tr, &c, &entered(6));
        assert_eq!(rows[1], ("入手回合".to_owned(), "回合 6".to_owned()));
        let text_only = OppHandMarkerChipVM {
            round: None,
            ..entered(6)
        };
        let keys: Vec<String> = chip_tip_rows(tr, &c, &text_only)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(keys, ["来源"]);
        let renamed = OppHandMarkerChipVM {
            turn: UiText::raw("R6"),
            ..entered(6)
        };
        assert_eq!(chip_tip_rows(tr, &c, &renamed)[1].1, "回合 6");
    }

    /// 后手幸运币：按 `openingCoin` 不出回合标签（宿主给空文案；即使带了文案也不画），`data-opening-coin`、卡名与宝石照常，
    /// 提示的来源行写系统发放、没有「入手回合」；量宽用的胶囊（不带手牌）与实际胶囊同样没有回合标签。
    #[test]
    fn opening_coin_chip_shows_no_turn_label() {
        let tr = tr_zh();
        tr.set_dict(
            [
                ("overlay.oppHandSource", "来源"),
                ("overlay.oppHandCoinSource", "系统发放（后手幸运币）"),
                ("overlay.oppHandMarkTurn", "T{n}"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        );
        let mut coin = card(3, OppHandOrigin::Created);
        coin.opening_coin = Some(true);
        coin.card_id = Some("GAME_005".to_owned());
        coin.name = Some("幸运币".to_owned());
        coin.cost = Some(0);
        let host = OppHandMarkerChipVM {
            cost: Some(0),
            name: Some("幸运币".to_owned()),
            ..OppHandMarkerChipVM::default()
        };
        let slot = Slot {
            ix: 0,
            n: 1,
            drop: None,
        };
        let row = chip_row(tr, "zh-CN", slot, &host, Some(&coin));
        assert_eq!(row.turn, "");
        assert!(row.opening_coin);
        assert_eq!(
            (row.gem.as_deref(), row.name.as_deref(), row.badge),
            (Some("0"), Some("幸运币"), None)
        );
        assert_eq!(
            row.tip_kv.as_deref(),
            Some(r#"[["来源","系统发放（后手幸运币）"]]"#)
        );
        let labelled = OppHandMarkerChipVM {
            turn: UiText::with_vars("overlay.oppHandMarkTurn", [("n", UiText::raw("2"))]),
            ..host.clone()
        };
        assert_eq!(
            chip_row(tr, "zh-CN", slot, &labelled, Some(&coin)).turn,
            "",
            "回合标签按 openingCoin 判断，不看文案键"
        );
        assert_eq!(chip_row(tr, "zh-CN", slot, &host, None).turn, "");
    }

    /// 错排重量只跟字号倍率 / 悬浮层大小两项设置（[`chip_sizing`]）——拖拽回显、预览、锁定、
    /// 透明度这类别的设置变了值相等（`sizing` Memo 不通知，不多量一轮）；两项任一变了值不等。
    #[test]
    fn relayout_sizing_follows_only_font_scale_and_overlay_size() {
        let base = OvlSettings::default();
        let same = |edit: fn(&mut OvlSettings)| {
            let mut s = base.clone();
            edit(&mut s);
            chip_sizing(&s) == chip_sizing(&base)
        };
        assert!(
            same(|s| s.overlay_pos_opp_hand_markers.x += 40.0),
            "拖拽回显"
        );
        assert!(same(|s| s.overlay_preview = !s.overlay_preview));
        assert!(same(|s| s.click_through_locked = !s.click_through_locked));
        assert!(same(|s| s.overlay_opacity /= 2.0));
        assert!(same(|s| s.show_timer = !s.show_timer));
        assert!(!same(|s| s.overlay_font_scale += 0.25), "字号倍率");
        assert!(!same(|s| s.overlay_scale += 0.25), "悬浮层大小");
    }

    fn chip_gen(font_px: f64, settled: u32) -> ChipGen {
        ChipGen {
            font_px,
            scale: 1.0,
            settled,
            root_style: String::new(),
            lang: "zh-CN".to_owned(),
        }
    }

    /// 防布局抖动：同一种胶囊本代只量一次——命中不调 `measure`（不读 `offsetWidth`）；量不到的不进缓存。
    #[test]
    fn chip_size_cache_measures_each_kind_once() {
        let calls = Cell::new(0_u32);
        let read = |v: Option<(f64, f64)>| {
            calls.set(calls.get() + 1);
            v
        };
        let mut cache = ChipSizeCache::default();
        cache.begin(chip_gen(12.0, 0));
        assert_eq!(
            cache.size_of("a", || read(Some((40.0, 18.0)))),
            Some((40.0, 18.0))
        );
        assert_eq!(
            cache.size_of("a", || read(Some((99.0, 99.0)))),
            Some((40.0, 18.0)),
            "命中沿用首次读数"
        );
        assert_eq!(calls.get(), 1, "命中不读 DOM");
        assert_eq!(cache.size_of("b", || read(None)), None);
        assert_eq!(
            cache.size_of("b", || read(Some((52.0, 18.0)))),
            Some((52.0, 18.0)),
            "量不到（还没排版）不缓存，下一轮照量"
        );
        assert_eq!(calls.get(), 3);
        // 同一代再 begin 不清
        cache.begin(chip_gen(12.0, 0));
        assert_eq!(cache.size_of("a", || read(None)), Some((40.0, 18.0)));
        assert_eq!(calls.get(), 3);
    }

    /// 字号（客户区 / 字号倍率 / 悬浮层大小）或字体就绪纪元变了整表作废，重新量。
    #[test]
    fn chip_size_cache_clears_on_zoom_or_font_settle() {
        let mut cache = ChipSizeCache::default();
        cache.begin(chip_gen(12.0, 0));
        assert!(cache.size_of("a", || Some((40.0, 18.0))).is_some());
        cache.begin(chip_gen(12.0, 1));
        assert_eq!(
            cache.size_of("a", || Some((44.0, 18.0))),
            Some((44.0, 18.0)),
            "字体就绪后重量"
        );
        cache.begin(chip_gen(14.0, 1));
        assert_eq!(
            cache.size_of("a", || Some((50.0, 20.0))),
            Some((50.0, 20.0)),
            "字号变了重量"
        );
        let mut styled = chip_gen(14.0, 1);
        styled.root_style = "--overlay-font-scale: 1.2".to_owned();
        cache.begin(styled);
        assert_eq!(cache.size_of("a", || None), None, "根样式变了也作废");
    }

    /// 换语言（换字体栈）后，文本与语言无关的胶囊（未知牌）键不变，也得作废重量——
    /// `html[lang]` 进代；纪元换了（换语言 / 强制配色开关经 `layout::restyle`）同样作废。换回原语言同样重量（上一代已清）。
    #[test]
    fn chip_size_cache_clears_on_lang_or_restyle() {
        let mut cache = ChipSizeCache::default();
        cache.begin(chip_gen(12.0, 1));
        assert!(cache.size_of("?", || Some((30.0, 18.0))).is_some());
        let mut en = chip_gen(12.0, 1);
        en.lang = "en-US".to_owned();
        cache.begin(en);
        assert_eq!(
            cache.size_of("?", || Some((28.0, 18.0))),
            Some((28.0, 18.0)),
            "换语言：同键重量"
        );
        cache.begin(chip_gen(12.0, 1));
        assert_eq!(
            cache.size_of("?", || Some((30.0, 18.0))),
            Some((30.0, 18.0)),
            "换回中文：上一代已清，再量"
        );
        cache.begin(chip_gen(12.0, 2));
        assert_eq!(
            cache.size_of("?", || Some((32.0, 18.0))),
            Some((32.0, 18.0)),
            "强制配色开关（纪元换代）：重量"
        );
    }

    /// 缓存条数到上限整表清掉（防无界增长）。
    #[test]
    fn chip_size_cache_is_bounded() {
        let mut cache = ChipSizeCache::default();
        cache.begin(chip_gen(12.0, 0));
        for i in 0..=CHIP_CACHE_MAX {
            let _ = cache.size_of(&format!("k{i}"), || Some((1.0, 1.0)));
        }
        assert!(cache.sizes.len() <= CHIP_CACHE_MAX);
        assert_eq!(cache.sizes.len(), 1, "满了清掉，只剩刚记的那条");
    }

    /// 量宽键只看胶囊盒子的输入——错排（`lower` / `margin-top` / `data-drop`）、落位、锚点 / 提示（`opp.hand[i]`）
    /// 都不进键，所以 [`size_keys`] 不带错排、不带手牌算出的键与渲染出的胶囊一致；回合 / 宝石 / 卡名 / 角标 / 预备 / 增益 /
    /// 已知 / 久持变了就是另一种胶囊。
    #[test]
    fn size_key_follows_only_the_chip_box() {
        let hand = ts_hand();
        let plain = rows_for(&hand, None);
        let drops = ChipLayout {
            drops: vec![1, 0, 2, 0, 1],
            row_step: 20.0,
        };
        let dropped = rows_for(&hand, Some(&drops));
        assert!(dropped[0].class.split(' ').any(|c| c == "lower"));
        let tr = tr_zh();
        let n = hand.len();
        for (ix, (card, chip)) in hand.iter().enumerate() {
            let mut stripped = card.clone();
            stripped.entity_id = 999;
            stripped.possible_cards = None;
            stripped.creator_name = None;
            stripped.turns_in_hand = None;
            let bare = chip_row(
                tr,
                "zh-CN",
                Slot { ix, n, drop: None },
                chip,
                Some(&stripped),
            );
            assert_eq!(
                size_key(&dropped[ix]),
                size_key(&plain[ix]),
                "第 {ix} 张：错排不进键"
            );
            assert_eq!(
                size_key(&bare),
                size_key(&plain[ix]),
                "第 {ix} 张：锚点 / 提示不进键"
            );
        }
        let keys: Vec<String> = plain.iter().map(size_key).collect();
        for (i, a) in keys.iter().enumerate() {
            assert!(
                keys[i + 1..].iter().all(|b| b != a),
                "五枚胶囊互不相同：{keys:?}"
            );
        }
        let base = &plain[1];
        let key = size_key(base);
        let changed = |edit: fn(&mut ChipRow)| {
            let mut r = base.clone();
            edit(&mut r);
            size_key(&r)
        };
        assert_ne!(changed(|r| r.turn = "T12".to_owned()), key);
        assert_ne!(changed(|r| r.gem = Some("10".to_owned())), key);
        assert_ne!(changed(|r| r.name = None), key);
        assert_ne!(changed(|r| r.badge = Some("#i-steal")), key);
        assert_ne!(changed(|r| r.prepared = true), key);
        assert_ne!(changed(|r| r.buffs = Some("2".to_owned())), key);
        assert_ne!(changed(|r| r.class = "ohm-chip known aged".to_owned()), key);
        assert_eq!(
            changed(|r| r.class = "ohm-chip  known lower".to_owned()),
            key
        );
        assert_eq!(changed(|r| r.tip_kv = None), key);
        // 子节点边界不靠拼接巧合：宝石 "ab" + 无卡名 与 宝石 "a" + 卡名 "b" 不同
        let split = |gem: &str, name: Option<&str>| {
            let mut r = base.clone();
            r.gem = Some(gem.to_owned());
            r.name = name.map(str::to_owned);
            size_key(&r)
        };
        assert_ne!(split("ab", None), split("a", Some("b")));
    }

    /// 一轮量宽（[`chip_sizes`]）先按字号 / 缩放 / 就绪纪元换代再逐枚取——同代里同一种胶囊只读
    /// 一次 DOM、命中不读；就绪纪元或字号变了整表重读；读不到走估算；节点比键少按短的一边。
    #[test]
    fn layout_pass_regens_first_and_reads_only_on_miss() {
        let reads = RefCell::new(Vec::<usize>::new());
        let read = |n: &usize| {
            reads.borrow_mut().push(*n);
            [(40.0, 18.0), (52.0, 18.0), (60.0, 18.0)].get(*n).copied()
        };
        let estimate = |_: &usize| (1.0, 1.0);
        let keys = ["a", "b", "a"].map(str::to_owned);
        let mut cache = ChipSizeCache::default();
        let first = chip_sizes(&mut cache, chip_gen(12.0, 0), &keys, 0..3, read, estimate);
        assert_eq!(
            first,
            [(40.0, 18.0), (52.0, 18.0), (40.0, 18.0)],
            "第三枚与第一枚同种，沿用首次读数"
        );
        assert_eq!(*reads.borrow(), [0, 1], "同种只读一次");
        let again = chip_sizes(&mut cache, chip_gen(12.0, 0), &keys, 0..3, read, estimate);
        assert_eq!(again, first);
        assert_eq!(reads.borrow().len(), 2, "同代全命中，不读 DOM");
        let _ = chip_sizes(&mut cache, chip_gen(12.0, 1), &keys, 0..3, read, estimate);
        assert_eq!(*reads.borrow(), [0, 1, 0, 1], "字体就绪纪元变了先换代再量");
        let _ = chip_sizes(&mut cache, chip_gen(14.0, 1), &keys, 0..3, read, estimate);
        assert_eq!(reads.borrow().len(), 6, "字号变了重量");
        let short = chip_sizes(
            &mut ChipSizeCache::default(),
            chip_gen(12.0, 0),
            &keys,
            0..2,
            |_: &usize| None,
            estimate,
        );
        assert_eq!(
            short,
            [(1.0, 1.0), (1.0, 1.0)],
            "量不到走估算；节点少按短的一边"
        );
    }

    /// 对拍用的另一份胶囊盒模型（与 `estimate_chip_size` 各写各的，下面的对拍用例拿两者逐项比）：回合文字 + 图标数 +
    /// 宝石 + 增益。
    fn ts_chip_size(
        turn: &str,
        icons: usize,
        gem: Option<&str>,
        buff: Option<&str>,
        font: f64,
    ) -> (f64, f64) {
        let mut parts = vec![text_em(turn) * font];
        let mut content = font;
        parts.resize(parts.len() + icons, 16.0);
        if icons > 0 {
            content = content.max(16.0);
        }
        if let Some(g) = gem {
            parts.push((1.35 * font).max((text_em(g) + 0.4) * font));
            content = content.max(1.35 * font);
        }
        if let Some(b) = buff {
            parts.push(16.0 + 0.12 * font + text_em(b) * font);
            content = content.max(16.0);
        }
        let w =
            0.8 * font + 2.0 + parts.iter().sum::<f64>() + 0.25 * font * (parts.len() as f64 - 1.0);
        (w, content + 0.32 * font + 2.0)
    }

    /// 金标 9 张在拥挤态下的胶囊子节点（揭示牌只留回合 + 宝石，未知生成牌留回合 + 来源）。
    fn compact_parts() -> Vec<Vec<(ChipPart, String)>> {
        let t = |s: &str| (ChipPart::Text, s.to_owned());
        let gem = |s: &str| (ChipPart::Gem, s.to_owned());
        let src = (ChipPart::Icon, String::new());
        vec![
            vec![t("T1")],
            vec![t("T2")],
            vec![t("T2"), gem("2")],
            vec![t("T3")],
            vec![t("T4"), src.clone()],
            vec![t("T5")],
            vec![t("T6"), gem("3")],
            vec![t("T6"), src],
            vec![t("T6")],
        ]
    }

    #[test]
    fn estimate_matches_the_ts_box_model() {
        let font = opp_hand_marker_font_px(1080.0, 1.0, 1.0);
        let specs = [("T1", 0, None), ("T2", 0, Some("2")), ("T4", 1, None)];
        let parts = compact_parts();
        for ((turn, icons, gem), p) in specs.into_iter().zip([&parts[0], &parts[2], &parts[4]]) {
            let (w, h) = estimate_chip_size(p, font);
            let (tw, th) = ts_chip_size(turn, icons, gem, None, font);
            assert!(
                (w - tw).abs() < 1e-9 && (h - th).abs() < 1e-9,
                "{turn}: {w}x{h} vs {tw}x{th}"
            );
        }
        // 增益格：图标 + 0.12em + 计数；整枚不超过 14em
        let buff = [
            (ChipPart::Text, "T2".to_owned()),
            (ChipPart::Buff, "1".to_owned()),
        ];
        let (w, h) = estimate_chip_size(&buff, font);
        let (tw, th) = ts_chip_size("T2", 0, None, Some("1"), font);
        assert!((w - tw).abs() < 1e-9 && (h - th).abs() < 1e-9);
        let long = [(ChipPart::Text, "暴风城勇士暴风城勇士暴风城勇士".to_owned())];
        assert!((estimate_chip_size(&long, font).0 - (14.0 * font + 2.0)).abs() < 1e-9);
        // class → 种类：`ohm-src ohm-prep` 也是图标格
        assert_eq!(part_kind("ohm-src ohm-prep"), ChipPart::Icon);
        assert_eq!(part_kind("ohm-gem"), ChipPart::Gem);
        assert_eq!(part_kind("ohm-buff"), ChipPart::Buff);
        assert_eq!(part_kind("ohm-turn"), ChipPart::Text);
        assert!((text_em("T2火") - 2.2).abs() < 1e-9);
    }

    fn overlap_ratio(a: &OhmChipBox, ay: f64, b: &OhmChipBox, by: f64) -> f64 {
        let ix =
            (a.cx + a.w / 2.0).min(b.cx + b.w / 2.0) - (a.cx - a.w / 2.0).max(b.cx - b.w / 2.0);
        let iy = (ay + a.h).min(by + b.h) - ay.max(by);
        if ix <= 0.0 || iy <= 0.0 {
            return 0.0;
        }
        (ix * iy) / (a.w * a.h).min(b.w * b.h)
    }

    /// 固定九胶囊布局模型：估算尺寸 → 本模块的
    /// `chip_layout`（扇形表 + 缩放补偿 + 错排）→ 按 margin-top 复原上缘，两两重叠 ≤10%、最多下移 3 排；
    /// margin-top / data-drop / .lower 三者同步。
    #[test]
    fn dense_golden_hand_does_not_overlap() {
        for (h, scale) in [
            (800.0, 1.0),
            (800.0, 1.1),
            (768.0, 1.0),
            (1080.0, 1.0),
            (1080.0, 1.4),
        ] {
            let font = opp_hand_marker_font_px(h, 1.0, scale);
            let sizes: Vec<(f64, f64)> = compact_parts()
                .iter()
                .map(|p| estimate_chip_size(p, font))
                .collect();
            let layout = chip_layout(&sizes, h, scale);
            assert_eq!(layout.drops.len(), 9);
            assert!(
                layout.drops.iter().all(|&d| d <= 3),
                "{h} s{scale}：错排过深 {:?}",
                layout.drops
            );
            let vh = h / 100.0;
            let boxes: Vec<(OhmChipBox, f64)> = sizes
                .iter()
                .enumerate()
                .map(|(i, &(w, ch))| {
                    let (l, t) = hand_arc_offset_vh(9, i);
                    let b = OhmChipBox {
                        cx: l * vh,
                        top: t * vh + (ch * (1.0 - scale)) / 2.0,
                        w: w * scale,
                        h: ch * scale,
                    };
                    let margin = drop_margin(layout.drops[i], layout.row_step)
                        .and_then(|m| m.trim_end_matches("px").parse::<f64>().ok())
                        .unwrap_or(0.0);
                    let top = b.top + margin;
                    (b, top)
                })
                .collect();
            for i in 0..boxes.len() {
                for j in i + 1..boxes.len() {
                    let r = overlap_ratio(&boxes[i].0, boxes[i].1, &boxes[j].0, boxes[j].1);
                    assert!(
                        r <= 0.1,
                        "{h} s{scale}：第 {i} / {j} 张压盖 {r}（drops {:?}）",
                        layout.drops
                    );
                }
            }
            // 渲染值：只有下移过的胶囊带 .lower，margin-top 与 data-drop 同步
            let hand: Vec<(OppHandCardVM, OppHandMarkerChipVM)> = (0..9)
                .map(|_| (card(3, OppHandOrigin::Drawn), entered(2)))
                .collect();
            for (i, r) in rows_for(&hand, Some(&layout)).iter().enumerate() {
                let d = layout.drops[i];
                assert_eq!(r.drop.as_deref(), Some(d.to_string().as_str()));
                assert_eq!(
                    r.class.ends_with(" lower"),
                    d > 0,
                    "第 {i} 张 .lower 与 data-drop 不一致"
                );
                assert_eq!(
                    r.margin_top.is_none(),
                    d == 0,
                    "第 {i} 张 margin-top 与 data-drop 不一致"
                );
            }
        }
    }

    #[test]
    fn drop_margin_rounds_like_math_round() {
        assert_eq!(drop_margin(0, 17.3), None);
        assert_eq!(drop_margin(1, 17.3).as_deref(), Some("17px"));
        assert_eq!(
            drop_margin(2, 17.25).as_deref(),
            Some("35px"),
            "34.5 → 35（半数向 +∞）"
        );
        assert_eq!(chip_class(true, true, true), "ohm-chip known aged lower");
        assert_eq!(chip_class(false, false, false), "ohm-chip");
        assert!((pos_or_one(0.0) - 1.0).abs() < 1e-9 && (pos_or_one(f64::NAN) - 1.0).abs() < 1e-9);
        assert!((pos_or_one(1.25) - 1.25).abs() < 1e-9);
    }

    /// `hand_arc_offset_vh`（1 / 7 / 12 逐字对齐 Firestone 表，>12 按比例映射，越界不抛）与 `hand_markers_stage_rect`
    /// 逐条（几何函数本身归 `geometry.rs`，这里锁本层用到的口径；负下标在 usize 下无对应）。
    #[test]
    fn ts_arc_and_stage_vectors() {
        assert_eq!(hand_arc_offset_vh(1, 0), (-6.2, 5.8));
        assert_eq!(hand_arc_offset_vh(7, 0), (-21.2, 2.2));
        assert_eq!(hand_arc_offset_vh(7, 3), (-5.8, 6.2));
        assert_eq!(hand_arc_offset_vh(7, 6), (9.2, 3.8));
        let mid = hand_arc_offset_vh(7, 3).1;
        assert!(mid > hand_arc_offset_vh(7, 0).1 && mid > hand_arc_offset_vh(7, 6).1);
        assert_eq!(hand_arc_offset_vh(12, 0), (-21.8, 0.6));
        assert_eq!(hand_arc_offset_vh(12, 11), (10.6, 3.6));
        assert_eq!(hand_arc_offset_vh(15, 0), hand_arc_offset_vh(12, 0));
        assert_eq!(hand_arc_offset_vh(15, 14), hand_arc_offset_vh(12, 11));
        let lefts: Vec<f64> = (0..15).map(|i| hand_arc_offset_vh(15, i).0).collect();
        assert!(
            lefts.windows(2).all(|w| w[1] >= w[0]),
            "扇形回头了：{lefts:?}"
        );
        assert_eq!(hand_arc_offset_vh(3, 99), hand_arc_offset_vh(3, 2));
        assert_eq!(hand_arc_offset_vh(0, 0), (0.0, 5.8));

        let rect = |w: f64, h: f64| {
            let r = hand_markers_stage_rect(w, h);
            (r.width, r.height, r.default_x, r.default_y)
        };
        assert_eq!(rect(1920.0, 1080.0), (1080.0, 108.0, 420.0, 0.0));
        assert_eq!(rect(2560.0, 1440.0), (1440.0, 144.0, 560.0, 0.0));
        assert_eq!(rect(3440.0, 1440.0), (1440.0, 144.0, 1000.0, 0.0));
        assert_eq!(rect(800.0, 1200.0), (800.0, 120.0, 0.0, 0.0));
        let zero = hand_markers_stage_rect(0.0, 0.0);
        assert!(
            zero.width >= 1.0 && zero.height >= 0.0,
            "首帧 0×0 不得产出死舞台"
        );
    }

    /// `opp_hand_marker_font_px` 与「放得下就不动；放不下时取压得最少的那一排」逐条。
    #[test]
    fn ts_font_and_drop_vectors() {
        assert!(
            ((opp_hand_marker_font_px(1080.0, 1.0, 1.0) * 100.0).round() / 100.0 - 11.8).abs()
                < 1e-9
        );
        assert!((opp_hand_marker_font_px(800.0, 1.0, 1.0) - 9.0).abs() < 1e-9);
        assert!((opp_hand_marker_font_px(800.0, 1.0, 0.8) - 11.25).abs() < 1e-9);
        let b = |cx: f64, top: f64| OhmChipBox {
            cx,
            top,
            w: 40.0,
            h: 20.0,
        };
        assert_eq!(
            opp_hand_marker_drops(&[b(0.0, 10.0), b(60.0, 10.0)], 22.0, MAX_DROP),
            [0, 0]
        );
        let stacked = [b(0.0, 0.0), b(0.0, 0.0), b(0.0, 0.0)];
        assert_eq!(opp_hand_marker_drops(&stacked, 22.0, MAX_DROP), [0, 1, 2]);
        assert_eq!(opp_hand_marker_drops(&stacked, 22.0, 1), [0, 1, 1]);
    }

    #[test]
    fn r8_03_compact_mini_art_dredge_prepare_discount_and_sequence() {
        let tr = tr_with(&[
            ("overlay.oppHandMarkTurn", "T{n}"),
            ("overlay.oppHandSource", "来源"),
            ("overlay.oppHandDrawn", "抽到"),
            ("overlay.oppHandDredged", "探底"),
            ("overlay.deckKnown.dredge", "探底"),
            ("overlay.oppHandSeq", "入手序号"),
            ("legend.mark.prepared", "已预备"),
            ("overlay.oppHandPreparedDiscount", "下回合减 {n} 费"),
        ]);
        let mut c = card(5, OppHandOrigin::Drawn);
        c.card_id = Some("CS2_029".to_owned());
        c.name = Some("火球术".to_owned());
        c.cost = Some(2);
        c.dredged = Some(true);
        c.prepared = Some(true);
        c.prepare_discount = Some(2);
        c.sequence_info = Some("=1".to_owned());
        let chip = OppHandMarkerChipVM {
            badge: Some(OppHandMarkerBadge::Dredged),
            prepared: Some(true),
            prepare_discount: Some(2),
            cost: Some(2),
            sequence_info: Some("=1".to_owned()),
            ..entered(3)
        };
        let normal = chip_row_mode(
            tr,
            "zh-CN",
            Slot {
                ix: 0,
                n: 4,
                drop: None,
            },
            &chip,
            Some(&c),
            false,
            false,
        );
        assert_eq!(normal.art, Some(("CS2_029".to_owned(), false, false)));
        assert_eq!(normal.badge, Some("#i-dredge"));
        assert_eq!(normal.prepare_discount.as_deref(), Some("-2"));
        assert_eq!(normal.cost_delta, None, "已由预备角标展示减费时不重复显示");
        assert_eq!(normal.gem_class, "ohm-gem cost-down");
        assert_eq!(normal.sequence_info.as_deref(), Some("=1"));

        let compact = chip_row_mode(
            tr,
            "zh-CN",
            Slot {
                ix: 0,
                n: 9,
                drop: None,
            },
            &chip,
            Some(&c),
            true,
            false,
        );
        assert_eq!(compact.art, Some(("CS2_029".to_owned(), false, true)));
        assert_eq!(part_kind("ohm-art mini"), ChipPart::ArtMini);
        assert_eq!(part_kind("ohm-src ohm-prep has-num"), ChipPart::Buff);

        let streamer = chip_row_mode(
            tr,
            "zh-CN",
            Slot {
                ix: 0,
                n: 9,
                drop: None,
            },
            &chip,
            Some(&c),
            true,
            true,
        );
        assert_eq!(streamer.art, None, "主播模式隐藏卡图头像");
    }
}
