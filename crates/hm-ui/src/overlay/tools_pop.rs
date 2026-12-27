//! 工具条的三个弹层内容（调整 / 切换卡组 / 区块），渲染进 `tools.rs` 的 `.tools-pop`。
//!
//! 内容打开时创建，分段档高亮订阅设置回推；区块翻转、钉高后重画相应弹层。收起只加 `hidden`。
//!
//! DOM（`components-overlay.css` 的 `.tools-pop .trow / .steps / .more`）：
//! - 行 `div.trow > span(标签) + 控件`；可点行再加 `.clickable`、`tabindex=0`、`role=button`（Enter /
//!   Space 等同点击），当前那套卡组加 `.on`；
//! - 分段档 `span.steps > span[.on]`；钉高 / 复位是 `button.btn.ghost.xs[.on] > svg.ic`（带 `data-tip` / `title`）；
//! - 末行 `div.trow.more > button.btn.ghost.xs > svg.ic(i-external) + span`。
//!
//! 「调整」弹层不放就地缩放档（悬浮层大小在设置页调）。

use std::cell::Cell;

use hm_contract::overlay::overlay_fold_family;
use hm_contract::types::{OverlayCountersLayout, SavedDeck};
use leptos::prelude::*;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;

use super::ctx::{OverlayCtx, PanelName, ToolKind};
use super::host;
use super::hud::{grave_collapsed, grave_head, set_grave_collapsed, Side};
use super::tools::{
    apply_deck, close_tool_pops, load_deck_lib, set_setting_one, switch_to_next_deck,
};
use crate::i18n::I18n;

/// 不透明度档位：落在设置页滑杆的栅格上（0.4–1、step 0.02，见单测
/// `opacity_steps_sit_on_settings_slider_grid`；.56 在浅色皮肤下限 .55 之上，
/// .86 与 `--panel-alpha` 的 CSS 缺省同值）。
const OPACITY_STEPS: [f64; 5] = [0.4, 0.56, 0.7, 0.86, 1.0];
const FONT_STEPS: [f64; 3] = [0.9, 1.0, 1.15];
const HUB_SCALE_STEPS: [f64; 4] = [0.85, 1.0, 1.15, 1.3];
const COUNTER_LAYOUTS: [(OverlayCountersLayout, &str); 3] = [
    (OverlayCountersLayout::Panel, "settings.countersLayoutPanel"),
    (OverlayCountersLayout::Hub, "settings.countersLayoutHub"),
    (OverlayCountersLayout::Both, "settings.countersLayoutBoth"),
];
/// 浮点比较容差：设置里的值可能是 0.7000000000000001。
const STEP_EPS: f64 = 1e-3;

/* ───────────────────────── 纯函数（原生单测） ───────────────────────── */

/// 分段档里离当前值最近的那一格（同距取先出现的）。
fn steps_active(values: &[f64], current: f64) -> f64 {
    let mut best = values.first().copied().unwrap_or(current);
    for &v in values {
        if (v - current).abs() < (best - current).abs() {
            best = v;
        }
    }
    best
}

/// 档位标签：`v * 100` 取整（`f64::round` 半数远离零；档位都是正数，即四舍五入）。
fn step_label(v: f64) -> String {
    ((v * 100.0).round() as i64).to_string()
}

/// 本面板的尺寸键（只有卡组 / 对手面板能钉高）。
const fn size_key(panel: PanelName) -> Option<&'static str> {
    match panel {
        PanelName::Deck => Some("overlaySizeDeck"),
        PanelName::Opp => Some("overlaySizeOpp"),
        PanelName::Bg | PanelName::Arena => None,
    }
}

/// 本面板的位置键。
const fn pos_key(panel: PanelName) -> &'static str {
    match panel {
        PanelName::Deck => "overlayPosDeck",
        PanelName::Opp => "overlayPosOpp",
        PanelName::Bg => "overlayPosBg",
        PanelName::Arena => "overlayPosArenaDeck",
    }
}

/// 面板根节点 id（钉高要量它的 `offsetHeight`）。
const fn panel_id(panel: PanelName) -> &'static str {
    match panel {
        PanelName::Deck => "deck-panel",
        PanelName::Opp => "opp-panel",
        PanelName::Bg => "bg-panel",
        PanelName::Arena => "arena-draft-panel",
    }
}

/// 钉高写入值：已钉（`h > 0`）→ 解钉写 0；未钉 → 写面板此刻高度（取整）。
fn pin_height_value(cur_h: f64, panel_offset_h: f64) -> i64 {
    if cur_h > 0.0 {
        0
    } else {
        panel_offset_h.round() as i64
    }
}

/// 当前生效卡组在库里的下标：认哪一套是宿主的结论 `DeckVM.libDeckId`（库里那套的
/// `SavedDeck.id`；宿主先比卡组码文本、认不出再比牌表指纹），这里只按 id 找行。
/// 没有卡组码、或库里没有同牌表的一套时宿主缺省，没有一行标 `.on`。
fn deck_index_of(decks: &[SavedDeck], lib_deck_id: Option<&str>) -> Option<usize> {
    let id = lib_deck_id.filter(|id| !id.is_empty())?;
    decks.iter().position(|d| d.id == id)
}

/// 卡组库一行的显示名（去首尾空白，空名退回缺省）。
fn deck_display_name(name: &str, fallback: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

/// 切换卡组弹层里的一行。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct DeckPickRow {
    name: String,
    code: String,
    on: bool,
}

fn deck_pick_rows(
    decks: &[SavedDeck],
    lib_deck_id: Option<&str>,
    fallback: &str,
) -> Vec<DeckPickRow> {
    let cur = deck_index_of(decks, lib_deck_id);
    decks
        .iter()
        .enumerate()
        .map(|(i, d)| DeckPickRow {
            name: deck_display_name(&d.name, fallback),
            code: d.code.clone(),
            on: cur == Some(i),
        })
        .collect()
}

/// 「区块」弹层的一格怎么翻（走既有本地折叠键，不写 `show*`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockToggle {
    /// 固定折叠键（`OverlayFoldKey::as_str()`）
    Fold(&'static str),
    /// 备牌是一族（每组一把 `spare:<id>`）：这一格管整族
    SpareFamily,
    /// 墓地折叠态（状态归 `hud/`）
    Grave(Side),
}

/// 标签键 + 翻法（墓地那格的标签要带张数，渲染时再填）。
fn block_toggles(panel: PanelName) -> &'static [(&'static str, BlockToggle)] {
    const DECK: [(&str, BlockToggle); 5] = [
        ("deck.sideboard", BlockToggle::SpareFamily),
        ("overlay.effects", BlockToggle::Fold("fxMine")),
        ("overlay.playOrderMine", BlockToggle::Fold("poMine")),
        ("overlay.myOther", BlockToggle::Fold("myOther")),
        ("overlay.graveyard", BlockToggle::Grave(Side::Mine)),
    ];
    const OPP: [(&str, BlockToggle); 4] = [
        ("overlay.secrets", BlockToggle::Fold("secrets")),
        ("overlay.effects", BlockToggle::Fold("fxOpp")),
        ("overlay.playOrderOpp", BlockToggle::Fold("poOpp")),
        ("overlay.graveyard", BlockToggle::Grave(Side::Opp)),
    ];
    match panel {
        PanelName::Deck => &DECK,
        PanelName::Opp => &OPP,
        PanelName::Bg | PanelName::Arena => &[],
    }
}

/* ───────────────────────── 弹层状态 ───────────────────────── */

/// 每块面板一份：最近一次画的是哪种弹层、第几次画（再开 / 区块翻转 / 钉高后 +1）、切换卡组弹层拉回来的库。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct PopState {
    kind: Option<ToolKind>,
    rev: u32,
    /// `None` = 载入中（只画「载入中」一行）
    decks: Option<Vec<DeckPickRow>>,
}

thread_local! {
    static POPS: [ArcRwSignal<PopState>; 4] =
        std::array::from_fn(|_| ArcRwSignal::new(PopState::default()));
}

fn pop_state(panel: PanelName) -> ArcRwSignal<PopState> {
    POPS.with(|pops| pops[panel as usize].clone())
}

/// 原样再画一次（区块翻转 / 钉高之后）。
fn redraw(panel: PanelName) {
    pop_state(panel).update(|s| s.rev = s.rev.wrapping_add(1));
}

/// 打开前重画：切换卡组弹层先画「载入中」，
/// 拉回卡组库后若弹层没被改画成别的（同一次 `rev`）再换成列表。
pub(super) fn render_pop(ctx: OverlayCtx, panel: PanelName, kind: ToolKind) {
    let state = pop_state(panel);
    let mut rev = 0;
    state.update(|s| {
        s.kind = Some(kind);
        s.rev = s.rev.wrapping_add(1);
        s.decks = None;
        rev = s.rev;
    });
    if kind != ToolKind::Deck {
        return;
    }
    leptos::task::spawn_local(async move {
        let decks = load_deck_lib().await;
        // 「当前那套」读宿主 `deck.libDeckId`（库存 / 改 / 删成功后宿主另推一帧，局外也是新的）
        let lib_deck_id = ctx
            .frame
            .deck
            .try_with_untracked(|d| d.as_ref().and_then(|d| d.lib_deck_id.clone()))
            .flatten();
        let fallback = ctx.tr.now().text("overlay.myDeck");
        let rows = deck_pick_rows(&decks, lib_deck_id.as_deref(), &fallback);
        pop_state(panel).maybe_update(|s| {
            let still = s.rev == rev && s.kind == Some(ToolKind::Deck);
            if still {
                s.decks = Some(rows);
            }
            still
        });
    });
}

/* ───────────────────────── 命令式 DOM 与容器委托 ───────────────────────── */

use super::dom::{append_svg_ic, append_text_span, dom_el as make_el};

/// 可点行的键盘激活：容器委托在 `.tools-pop` 上，聚焦在非 `<button>` 的 `[role=button]` 时 Enter / Space 转点击。
pub(super) fn kbd_click(ev: web_sys::KeyboardEvent) {
    if ev.repeat() {
        return;
    }
    let key = ev.key();
    if key != "Enter" && key != " " {
        return;
    }
    let Some(el) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.closest("[role=\"button\"]").ok().flatten())
        .filter(|el| !el.tag_name().eq_ignore_ascii_case("BUTTON"))
        .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
    else {
        return;
    };
    ev.prevent_default();
    el.click();
}

fn append_label_row(doc: &web_sys::Document, host: &web_sys::Element, label: &str) {
    if let Some(row) = make_el(doc, "div", "trow") {
        append_text_span(doc, &row, label);
        let _ = host.append_child(&row);
    }
}

fn append_more_link(
    doc: &web_sys::Document,
    host: &web_sys::Element,
    label: &str,
    tab: &'static str,
    anchor: Option<&'static str>,
) {
    let Some(row) = make_el(doc, "div", "trow more") else {
        return;
    };
    let Some(btn) = make_el(doc, "button", "btn ghost xs") else {
        return;
    };
    let _ = btn.set_attribute("type", "button");
    let _ = btn.set_attribute("data-pop-act", "more");
    let _ = btn.set_attribute("data-more-tab", tab);
    if let Some(a) = anchor {
        let _ = btn.set_attribute("data-more-anchor", a);
    }
    append_svg_ic(doc, &btn, "#i-external");
    append_text_span(doc, &btn, label);
    let _ = row.append_child(&btn);
    let _ = host.append_child(&row);
}

fn append_clickable_row(
    doc: &web_sys::Document,
    host: &web_sys::Element,
    on: bool,
    label: &str,
    chevron: Option<&str>,
    act: &str,
    extra: Option<(&str, &str)>,
) {
    let cls = if on {
        "trow clickable on"
    } else {
        "trow clickable"
    };
    let Some(row) = make_el(doc, "div", cls) else {
        return;
    };
    let _ = row.set_attribute("tabindex", "0");
    let _ = row.set_attribute("role", "button");
    let _ = row.set_attribute("data-pop-act", act);
    if let Some((k, v)) = extra {
        let _ = row.set_attribute(k, v);
    }
    append_text_span(doc, &row, label);
    if let Some(href) = chevron {
        append_svg_ic(doc, &row, href);
    }
    let _ = host.append_child(&row);
}

fn make_steps_shell(
    doc: &web_sys::Document,
    host: &web_sys::Element,
    label: &str,
) -> Option<web_sys::Element> {
    let row = make_el(doc, "div", "trow")?;
    append_text_span(doc, &row, label);
    let steps = make_el(doc, "span", "steps")?;
    let _ = steps.set_attribute("role", "group");
    let _ = steps.set_attribute("aria-label", label);
    let _ = row.append_child(&steps);
    let _ = host.append_child(&row);
    Some(steps)
}

fn append_step_cell(
    doc: &web_sys::Document,
    steps: &web_sys::Element,
    on: bool,
    act: &str,
    extra: (&str, &str),
    extra2: Option<(&str, &str)>,
    text: &str,
) {
    let Some(cell) = make_el(doc, "span", if on { "on" } else { "" }) else {
        return;
    };
    let _ = cell.set_attribute("role", "button");
    let _ = cell.set_attribute("tabindex", "0");
    let _ = cell.set_attribute("aria-pressed", if on { "true" } else { "false" });
    let _ = cell.set_attribute("data-pop-act", act);
    let _ = cell.set_attribute(extra.0, extra.1);
    if let Some((k, v)) = extra2 {
        let _ = cell.set_attribute(k, v);
    }
    cell.set_text_content(Some(text));
    let _ = steps.append_child(&cell);
}

fn append_steps_row(
    doc: &web_sys::Document,
    host: &web_sys::Element,
    label: &str,
    values: &'static [f64],
    current: f64,
    key: &'static str,
) {
    let Some(steps) = make_steps_shell(doc, host, label) else {
        return;
    };
    let active = steps_active(values, current);
    for (idx, &v) in values.iter().enumerate() {
        append_step_cell(
            doc,
            &steps,
            (v - active).abs() < STEP_EPS,
            "step",
            ("data-step-key", key),
            Some(("data-step-idx", &idx.to_string())),
            &step_label(v),
        );
    }
}

fn append_icon_btn_row(
    doc: &web_sys::Document,
    host: &web_sys::Element,
    label: &str,
    on: bool,
    href: &str,
    act: &str,
) {
    let Some(row) = make_el(doc, "div", "trow") else {
        return;
    };
    append_text_span(doc, &row, label);
    let cls = if on {
        "btn ghost xs on"
    } else {
        "btn ghost xs"
    };
    if let Some(btn) = make_el(doc, "button", cls) {
        let _ = btn.set_attribute("type", "button");
        let _ = btn.set_attribute("aria-label", label);
        let _ = btn.set_attribute("data-tip", label);
        let _ = btn.set_attribute("title", label);
        let _ = btn.set_attribute("data-pop-act", act);
        if act == "pin" {
            let _ = btn.set_attribute("aria-pressed", if on { "true" } else { "false" });
        }
        append_svg_ic(doc, &btn, href);
        let _ = row.append_child(&btn);
    }
    let _ = host.append_child(&row);
}

fn append_layout_steps_row(
    doc: &web_sys::Document,
    host: &web_sys::Element,
    tr: &I18n,
    current: OverlayCountersLayout,
) {
    let label = tr.text("settings.overlayCountersLayout");
    let Some(steps) = make_steps_shell(doc, host, &label) else {
        return;
    };
    for (mode, label_key) in COUNTER_LAYOUTS {
        append_step_cell(
            doc,
            &steps,
            mode == current,
            "counter-layout",
            ("data-layout-val", mode.as_str()),
            None,
            &tr.text(label_key),
        );
    }
}

fn render_adjust_dom(
    ctx: OverlayCtx,
    panel: PanelName,
    tr: &I18n,
    doc: &web_sys::Document,
    host: &web_sys::Element,
) {
    let snapshot = ctx.frame.settings.with_untracked(|s| {
        s.as_ref().map(|s| {
            let size = match panel {
                PanelName::Deck => Some((s.overlay_size_deck.w, s.overlay_size_deck.h)),
                PanelName::Opp => Some((s.overlay_size_opp.w, s.overlay_size_opp.h)),
                PanelName::Bg | PanelName::Arena => None,
            };
            (
                s.overlay_opacity,
                s.overlay_font_scale,
                s.overlay_counters_layout,
                s.overlay_counters_hub_scale,
                size,
            )
        })
    });
    let Some((opacity, font_scale, counters_layout, hub_scale, size)) = snapshot else {
        return;
    };
    append_steps_row(
        doc,
        host,
        &tr.text("tools.opacity"),
        &OPACITY_STEPS,
        opacity,
        "overlayOpacity",
    );
    append_steps_row(
        doc,
        host,
        &tr.text("tools.fontSize"),
        &FONT_STEPS,
        font_scale,
        "overlayFontScale",
    );
    if ctx.solo.is_none() && matches!(panel, PanelName::Deck | PanelName::Opp) {
        append_layout_steps_row(doc, host, tr, counters_layout);
        if counters_layout != OverlayCountersLayout::Panel {
            append_steps_row(
                doc,
                host,
                &tr.text("settings.overlayCountersHubScale"),
                &HUB_SCALE_STEPS,
                hub_scale,
                "overlayCountersHubScale",
            );
        }
    }
    if let Some((_, (_, cur_h))) = size_key(panel).zip(size) {
        append_icon_btn_row(
            doc,
            host,
            &tr.text("tools.pinHeight"),
            cur_h > 0.0,
            "#i-pin",
            "pin",
        );
    }
    append_icon_btn_row(
        doc,
        host,
        &tr.text("tools.resetPos"),
        false,
        "#i-reset",
        "reset",
    );
    append_more_link(
        doc,
        host,
        &tr.text("tools.moreSettings"),
        "settings",
        Some("set-opacity"),
    );
}

fn render_deck_dom(
    tr: &I18n,
    doc: &web_sys::Document,
    host: &web_sys::Element,
    decks: Option<&[DeckPickRow]>,
) {
    let Some(decks) = decks else {
        append_label_row(doc, host, &tr.text("tools.deckLoading"));
        return;
    };
    if decks.is_empty() {
        append_label_row(doc, host, &tr.text("tools.deckLibEmpty"));
        append_more_link(doc, host, &tr.text("tools.deckLibOpen"), "decklib", None);
        return;
    }
    append_clickable_row(
        doc,
        host,
        false,
        &tr.text("tools.deckNext"),
        Some("#i-chevron-right"),
        "deck-next",
        None,
    );
    for d in decks {
        append_clickable_row(
            doc,
            host,
            d.on,
            &d.name,
            None,
            "deck-pick",
            Some(("data-deck-code", &d.code)),
        );
    }
    append_more_link(doc, host, &tr.text("tools.deckLibOpen"), "decklib", None);
}

fn attached_spare_owners(ctx: OverlayCtx) -> Vec<String> {
    ctx.frame.deck.with_untracked(|d| {
        let Some(d) = d.as_ref() else {
            return Vec::new();
        };
        d.sideboards
            .iter()
            .filter(|g| {
                !g.owner_card_id.is_empty()
                    && d.cards.iter().any(|c| {
                        c.hidden != Some(true)
                            && !c.card_id.is_empty()
                            && c.card_id == g.owner_card_id
                    })
            })
            .map(|g| g.owner_card_id.clone())
            .collect()
    })
}

fn block_collapsed(ctx: OverlayCtx, toggle: BlockToggle) -> bool {
    match toggle {
        BlockToggle::Fold(key) => ctx.ui.collapsed(key),
        BlockToggle::SpareFamily => {
            let attached = attached_spare_owners(ctx);
            if !attached.is_empty() {
                ctx.ui.folds.with(|m| {
                    attached
                        .iter()
                        .all(|id| m.get(&format!("spareInline:{id}")) != Some(&false))
                })
            } else {
                ctx.ui.collapsed("spare")
            }
        }
        BlockToggle::Grave(side) => grave_collapsed(side),
    }
}

/// 翻一格；面板随折叠表 / 墓地信号自己重画。
fn flip_block(ctx: OverlayCtx, toggle: BlockToggle) {
    match toggle {
        BlockToggle::Fold(key) => ctx.ui.toggle(key),
        BlockToggle::SpareFamily => {
            // 基键、全部 `spare:<id>` 与内联 `spareInline:<id>` 同步切换
            let family = "spare";
            let attached = attached_spare_owners(ctx);
            let collapsed = if !attached.is_empty() {
                !ctx.ui.folds.with_untracked(|m| {
                    attached
                        .iter()
                        .all(|id| m.get(&format!("spareInline:{id}")) != Some(&false))
                })
            } else {
                !ctx.ui
                    .folds
                    .with_untracked(|m| m.get(family).copied().unwrap_or(false))
            };
            ctx.ui.folds.update(|m| {
                m.insert(family.to_owned(), collapsed);
                for (key, value) in m.iter_mut() {
                    if overlay_fold_family(key) == family || key.starts_with("spareInline:") {
                        *value = collapsed;
                    }
                }
                for id in &attached {
                    m.insert(format!("spareInline:{id}"), collapsed);
                }
            });
        }
        BlockToggle::Grave(side) => set_grave_collapsed(side, !grave_collapsed(side)),
    }
}

fn render_blocks_dom(
    ctx: OverlayCtx,
    panel: PanelName,
    tr: &I18n,
    doc: &web_sys::Document,
    host: &web_sys::Element,
) {
    for (idx, &(key, toggle)) in block_toggles(panel).iter().enumerate() {
        let label = match toggle {
            BlockToggle::Grave(side) => {
                let total = ctx.frame.grave.with_untracked(|g| {
                    g.as_ref().and_then(|g| match side {
                        Side::Mine => g.mine_total,
                        Side::Opp => g.opp_total,
                    })
                });
                grave_head(tr, total)
            }
            BlockToggle::Fold(_) | BlockToggle::SpareFamily => tr.text(key),
        };
        let href = if block_collapsed(ctx, toggle) {
            "#i-chevron-right"
        } else {
            "#i-chevron-down"
        };
        let idx_s = idx.to_string();
        append_clickable_row(
            doc,
            host,
            false,
            &label,
            Some(href),
            "block",
            Some(("data-block-idx", &idx_s)),
        );
    }
    append_more_link(
        doc,
        host,
        &tr.text("tools.showBlocks"),
        "settings",
        Some("set-show-counters"),
    );
}

#[inline(never)]
fn render_pop_dom(
    ctx: OverlayCtx,
    panel: PanelName,
    host: &web_sys::Element,
    kind: Option<ToolKind>,
    decks: Option<&[DeckPickRow]>,
) {
    let Some(doc) = host.owner_document() else {
        return;
    };
    host.set_inner_html("");
    let Some(kind) = kind else {
        return;
    };
    let tr = ctx.tr.now();
    match kind {
        ToolKind::Adjust => render_adjust_dom(ctx, panel, &tr, &doc, host),
        ToolKind::Blocks => render_blocks_dom(ctx, panel, &tr, &doc, host),
        ToolKind::Deck => render_deck_dom(&tr, &doc, host, decks),
    }
}

fn sync_adjust_steps(
    host: &web_sys::Element,
    opacity: f64,
    font_scale: f64,
    counters_layout: OverlayCountersLayout,
    hub_scale: f64,
    pinned_h: bool,
) {
    if let Ok(list) = host.query_selector_all("[data-pop-act=\"step\"]") {
        let op_act = steps_active(&OPACITY_STEPS, opacity);
        let fs_act = steps_active(&FONT_STEPS, font_scale);
        let hs_act = steps_active(&HUB_SCALE_STEPS, hub_scale);
        for i in 0..list.length() {
            let Some(el) = list
                .get(i)
                .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            else {
                continue;
            };
            let key = el.get_attribute("data-step-key").unwrap_or_default();
            let idx = el
                .get_attribute("data-step-idx")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(usize::MAX);
            let on = match key.as_str() {
                "overlayOpacity" => OPACITY_STEPS
                    .get(idx)
                    .is_some_and(|&v| (v - op_act).abs() < STEP_EPS),
                "overlayFontScale" => FONT_STEPS
                    .get(idx)
                    .is_some_and(|&v| (v - fs_act).abs() < STEP_EPS),
                "overlayCountersHubScale" => HUB_SCALE_STEPS
                    .get(idx)
                    .is_some_and(|&v| (v - hs_act).abs() < STEP_EPS),
                _ => false,
            };
            el.set_class_name(if on { "on" } else { "" });
            let _ = el.set_attribute("aria-pressed", if on { "true" } else { "false" });
        }
    }
    if let Ok(list) = host.query_selector_all("[data-pop-act=\"counter-layout\"]") {
        for i in 0..list.length() {
            let Some(el) = list
                .get(i)
                .and_then(|n| n.dyn_into::<web_sys::Element>().ok())
            else {
                continue;
            };
            let on =
                el.get_attribute("data-layout-val").as_deref() == Some(counters_layout.as_str());
            el.set_class_name(if on { "on" } else { "" });
            let _ = el.set_attribute("aria-pressed", if on { "true" } else { "false" });
        }
    }
    if let Ok(Some(pin_btn)) = host.query_selector("[data-pop-act=\"pin\"]") {
        let _ = pin_btn.class_list().toggle_with_force("on", pinned_h);
        let _ = pin_btn.set_attribute("aria-pressed", if pinned_h { "true" } else { "false" });
    }
}

/// `.tools-pop` 点击委托：按 `data-pop-act` 分派。
#[inline(never)]
pub(super) fn on_pop_click(ctx: OverlayCtx, panel: PanelName, ev: web_sys::MouseEvent) {
    let Some(act_el) = ev
        .target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .and_then(|el| el.closest("[data-pop-act]").ok().flatten())
    else {
        return;
    };
    let act = act_el.get_attribute("data-pop-act").unwrap_or_default();
    ev.stop_propagation();
    match act.as_str() {
        "step" => {
            let key = act_el.get_attribute("data-step-key").unwrap_or_default();
            let idx = act_el
                .get_attribute("data-step-idx")
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap_or(usize::MAX);
            let val = match key.as_str() {
                "overlayOpacity" => OPACITY_STEPS.get(idx).map(|&v| ("overlayOpacity", v)),
                "overlayFontScale" => FONT_STEPS.get(idx).map(|&v| ("overlayFontScale", v)),
                "overlayCountersHubScale" => HUB_SCALE_STEPS
                    .get(idx)
                    .map(|&v| ("overlayCountersHubScale", v)),
                _ => None,
            };
            if let Some((k, v)) = val {
                set_setting_one(k, Value::from(v));
            }
        }
        "counter-layout" => {
            let val = act_el.get_attribute("data-layout-val").unwrap_or_default();
            if matches!(val.as_str(), "panel" | "hub" | "both") {
                set_setting_one("overlayCountersLayout", Value::String(val));
            }
        }
        "pin" => {
            let Some(key) = size_key(panel) else {
                return;
            };
            let cur = ctx.frame.settings.with_untracked(|s| {
                s.as_ref().and_then(|s| match panel {
                    PanelName::Deck => Some((s.overlay_size_deck.w, s.overlay_size_deck.h)),
                    PanelName::Opp => Some((s.overlay_size_opp.w, s.overlay_size_opp.h)),
                    PanelName::Bg | PanelName::Arena => None,
                })
            });
            let Some((cur_w, cur_h)) = cur else {
                return;
            };
            let offset_h = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id(panel_id(panel)))
                .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
                .map_or(0.0, |el| f64::from(el.offset_height()));
            let h = pin_height_value(cur_h, offset_h);
            let next_pinned = h > 0;
            let _ = act_el.class_list().toggle_with_force("on", next_pinned);
            let _ =
                act_el.set_attribute("aria-pressed", if next_pinned { "true" } else { "false" });
            set_setting_one(key, json!({ "w": cur_w, "h": h }));
        }
        "reset" => {
            set_setting_one(pos_key(panel), json!({ "x": -1, "y": -1 }));
        }
        "more" => {
            let tab = act_el.get_attribute("data-more-tab").unwrap_or_default();
            if !tab.is_empty() {
                let anchor = act_el.get_attribute("data-more-anchor");
                host::focus_main(&tab, anchor.as_deref());
            }
        }
        "block" => {
            if let Some(&(_, toggle)) = act_el
                .get_attribute("data-block-idx")
                .and_then(|s| s.parse::<usize>().ok())
                .and_then(|i| block_toggles(panel).get(i))
            {
                flip_block(ctx, toggle);
                redraw(panel);
            }
        }
        "deck-next" => {
            close_tool_pops(ctx);
            switch_to_next_deck(ctx.tr, panel);
        }
        "deck-pick" => {
            let code = act_el.get_attribute("data-deck-code").unwrap_or_default();
            close_tool_pops(ctx);
            apply_deck(code);
        }
        _ => {}
    }
}

/// 挂载 `.tools-pop` 内容同步与「调整」档位高亮。
pub(super) fn mount_pop_body(
    ctx: OverlayCtx,
    panel: PanelName,
    pop_ref: NodeRef<leptos::html::Div>,
) {
    let state = pop_state(panel);
    crate::state::fx(move |_| {
        let _tr = ctx.tr.tracked();
        let PopState { kind, decks, .. } = state.get();
        let Some(el) = pop_ref.get() else {
            return;
        };
        untrack(|| render_pop_dom(ctx, panel, &el, kind, decks.as_deref()));
    });
    let state_adj = pop_state(panel);
    crate::state::fx(move |_| {
        if state_adj.with(|s| s.kind) != Some(ToolKind::Adjust) {
            return;
        }
        let Some(el) = pop_ref.get() else {
            return;
        };
        let (op, fs, cl, hs, pinned_h) = ctx.frame.settings.with(|s| {
            s.as_ref()
                .map_or((1.0, 1.0, OverlayCountersLayout::Panel, 1.0, false), |s| {
                    let ph = match panel {
                        PanelName::Deck => s.overlay_size_deck.h > 0.0,
                        PanelName::Opp => s.overlay_size_opp.h > 0.0,
                        PanelName::Bg | PanelName::Arena => false,
                    };
                    (
                        s.overlay_opacity,
                        s.overlay_font_scale,
                        s.overlay_counters_layout,
                        s.overlay_counters_hub_scale,
                        ph,
                    )
                })
        });
        sync_adjust_steps(&el, op, fs, cl, hs, pinned_h);
    });
    let prev_layout = Cell::new(u8::MAX);
    crate::state::fx(move |_| {
        let cur = ctx.frame.settings.with(|s| {
            s.as_ref()
                .map_or(u8::MAX, |s| s.overlay_counters_layout as u8)
        });
        if prev_layout.replace(cur) != cur
            && pop_state(panel).with_untracked(|s| s.kind) == Some(ToolKind::Adjust)
        {
            redraw(panel);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn saved(id: &str, name: &str, code: &str) -> SavedDeck {
        SavedDeck {
            id: id.to_owned(),
            name: name.to_owned(),
            code: code.to_owned(),
            ..SavedDeck::default()
        }
    }

    /// 不透明度档位落在设置页滑杆 0.4–1 / step 0.02 的栅格上，两端与滑杆一致。
    #[test]
    fn opacity_steps_sit_on_settings_slider_grid() {
        let (min, max, step) = (0.4, 1.0, 0.02);
        for v in OPACITY_STEPS {
            let k = (v - min) / step;
            assert!(v >= min - 1e-9 && v <= max + 1e-9, "{v}");
            assert!((k - k.round()).abs() < 1e-6, "{v} 不在栅格上");
        }
        assert_eq!(OPACITY_STEPS[0], min);
        assert_eq!(OPACITY_STEPS[OPACITY_STEPS.len() - 1], max);
        assert_eq!(
            OPACITY_STEPS.map(step_label),
            ["40", "56", "70", "86", "100"].map(str::to_owned)
        );
        assert_eq!(
            FONT_STEPS.map(step_label),
            ["90", "100", "115"].map(str::to_owned)
        );
    }

    /// 取最近的一格，同距取先出现的；浮点抖动（0.7000000000000001）仍落在 0.7。
    #[test]
    fn steps_active_picks_nearest_first_on_ties() {
        assert_eq!(steps_active(&OPACITY_STEPS, 0.700_000_000_000_000_1), 0.7);
        // 0.92 距 0.86 为 0.06、距 1.0 为 0.08；0.94 反过来（0.08 / 0.06）
        assert_eq!(steps_active(&OPACITY_STEPS, 0.92), 0.86);
        assert_eq!(steps_active(&OPACITY_STEPS, 0.94), 1.0);
        assert_eq!(steps_active(&OPACITY_STEPS, 0.97), 1.0);
        // 0.48 距 0.4 与 0.56 同为 0.08：取先出现的 0.4
        assert_eq!(steps_active(&[0.4, 0.56], 0.48), 0.4);
        assert_eq!(steps_active(&FONT_STEPS, 2.0), 1.15);
        assert_eq!(steps_active(&[], 0.5), 0.5);
    }

    #[test]
    fn pin_height_toggles_between_zero_and_measured() {
        assert_eq!(pin_height_value(320.0, 500.0), 0, "已钉高 → 解钉写 0");
        assert_eq!(
            pin_height_value(-1.0, 412.6),
            413,
            "自动高 → 钉成此刻高度（取整）"
        );
        assert_eq!(pin_height_value(0.0, 300.0), 300);
    }

    #[test]
    fn size_and_pos_keys_follow_ts_tables() {
        assert_eq!(size_key(PanelName::Deck), Some("overlaySizeDeck"));
        assert_eq!(size_key(PanelName::Opp), Some("overlaySizeOpp"));
        assert_eq!(size_key(PanelName::Bg), None);
        assert_eq!(pos_key(PanelName::Bg), "overlayPosBg");
        assert_eq!(pos_key(PanelName::Arena), "overlayPosArenaDeck");
    }

    /// 库里同牌表存了两份 + 另一套——标 `.on` 的是宿主 `deck.libDeckId` 指的那一套（宿主
    /// 先文本后牌表指纹认出，可以是副本那份，前端不再按卡组码比对），空名退回缺省名。
    #[test]
    fn deck_pick_rows_mark_current_and_trim_names() {
        let decks = [
            saved("d1", "  冰法 ", "AAECAR8AAAA="),
            saved("d2", "冰法（副本）", "### 冰法\nAAECAR8AAAA="),
            saved("d3", "", "AAECAR8BAAA="),
        ];
        let marks = |id: Option<&str>| {
            deck_pick_rows(&decks, id, "我的卡组")
                .into_iter()
                .map(|r| (r.name, r.on))
                .collect::<Vec<_>>()
        };
        let named = |on: [bool; 3]| {
            vec![
                ("冰法".to_owned(), on[0]),
                ("冰法（副本）".to_owned(), on[1]),
                ("我的卡组".to_owned(), on[2]),
            ]
        };
        assert_eq!(marks(Some("d1")), named([true, false, false]));
        assert_eq!(
            marks(Some("d2")),
            named([false, true, false]),
            "宿主按牌表指纹认出的分享整段那份"
        );
        assert_eq!(
            deck_pick_rows(&decks, Some("d3"), "x")[2].code,
            "AAECAR8BAAA="
        );
        assert_eq!(marks(None), named([false; 3]), "宿主缺省：没有一行标 .on");
        assert_eq!(marks(Some("")), named([false; 3]));
        assert_eq!(marks(Some("gone")), named([false; 3]), "库里已删掉的 id");
        assert_eq!(
            marks(Some("AAECAR8AAAA=")),
            named([false; 3]),
            "按 id 找，不再拿卡组码文本比"
        );
    }

    /// 卡组面板四格（备牌整族 / 持续物 / 入场序 / 墓地），对手面板四格，战棋无格。
    #[test]
    fn block_toggles_follow_visible_sections() {
        assert_eq!(
            block_toggles(PanelName::Deck)
                .iter()
                .map(|r| r.0)
                .collect::<Vec<_>>(),
            [
                "deck.sideboard",
                "overlay.effects",
                "overlay.playOrderMine",
                "overlay.myOther",
                "overlay.graveyard"
            ]
        );
        assert_eq!(
            block_toggles(PanelName::Opp)[0].1,
            BlockToggle::Fold("secrets")
        );
        assert_eq!(
            block_toggles(PanelName::Opp)[3].1,
            BlockToggle::Grave(Side::Opp)
        );
        assert!(block_toggles(PanelName::Bg).is_empty());
        // 固定折叠键都在契约的折叠键表里（防拼写漂移）
        for &(_, toggle) in block_toggles(PanelName::Deck)
            .iter()
            .chain(block_toggles(PanelName::Opp))
        {
            if let BlockToggle::Fold(key) = toggle {
                assert!(
                    hm_contract::overlay::OverlayFoldKey::from_key(key).is_some(),
                    "{key}"
                );
            }
        }
    }
}
