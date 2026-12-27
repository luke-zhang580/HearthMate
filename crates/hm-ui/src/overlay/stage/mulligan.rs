//! 留牌贴牌舞台 `#mulligan-stage`。
//!
//! 门与内容全是宿主的：`OverlayVM.panels.mulliganStage`（调度期且去掉幸运币后有 3–4 张）+ `OverlayVM.mulligan`
//! （逐格徽章文案 / 色阶 / 数值 / 样本量，`hm_core::overlay_stage`）。这里只把 VM 映射成
//! DOM（类名 / 文本），外加舞台几何（与竞技场三选一舞台同一套 1.4H × H，
//! `overlay::geometry::arena_draft_stage_*`）与格内字号倍率 `--mulligan-font-scale`。
//!
//! 更新：格列表是按下标的带键 `<For>`（格数 ±1 只增删那一格，不整列重建）+ 格级 Memo（按下标取本格 VM 渲染出的文本 /
//! 类名），格内容没变就不碰 DOM。

use std::time::Duration;

use hm_contract::overlay_stage::{
    MulliganDeckRowVM, MulliganFilterPillVM, MulliganStageCardVM, MulliganStageVM,
};
use hm_contract::types::{MulliganAdvice, MulliganLingerMode};
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;
use serde_json::{Map, Value};
use wasm_bindgen::JsCast;
use web_sys::Element;

fn linger_duration_ms(mode: MulliganLingerMode) -> Option<u64> {
    match mode {
        MulliganLingerMode::Off | MulliganLingerMode::Persist => None,
        MulliganLingerMode::Sec5 => Some(5_000),
        MulliganLingerMode::Sec10 => Some(10_000),
    }
}

/// 纯整型大样本缩写（W-7：零 Rust 浮点格式化）。
fn compact_sample(n: i64) -> String {
    if n >= 1_000_000 {
        let tenths = (n + 50_000) / 100_000;
        if tenths % 10 == 0 {
            format!("{}M", tenths / 10)
        } else {
            format!("{}.{}M", tenths / 10, tenths % 10)
        }
    } else if n >= 1_000 {
        let tenths = (n + 50) / 100;
        if tenths % 10 == 0 {
            format!("{}k", tenths / 10)
        } else {
            format!("{}.{}k", tenths / 10, tenths % 10)
        }
    } else {
        n.to_string()
    }
}

use super::{
    append_miss_chip, dom_card_row, dom_el, dom_text, dom_tip, install_stage_style, stage_pos,
    sticky, StageStyle, STAGE_MARGIN,
};
use crate::components::card_row;
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, OverlayCtx};
use crate::overlay::drag::{bind_stage_drag, StageKey};
use crate::overlay::geometry::{
    arena_draft_stage_pos, arena_draft_stage_rect, overlay_stage_scale,
};
use crate::overlay::layout::{use_viewport, Viewport};
use crate::ui_text;

/// 留牌舞台是否处于实时调度门开启状态：独立面板窗里恒 `false`。
fn stage_live_active(ctx: OverlayCtx) -> Memo<bool> {
    let solo = ctx.solo.is_some();
    crate::state::memo(move |_| {
        if solo {
            return false;
        }
        ctx.frame
            .overlay
            .with(|o| o.as_ref().is_some_and(|o| o.panels.mulligan_stage))
    })
}

/// 宿主当前帧附带的留牌舞台 VM（调度期实时 + 驻留期切片刷新）：独立面板窗里恒 `None`。
fn stage_host_vm(ctx: OverlayCtx) -> Memo<Option<MulliganStageVM>> {
    let solo = ctx.solo.is_some();
    crate::state::memo(move |_| {
        if solo {
            return None;
        }
        ctx.frame
            .overlay
            .with(|o| o.as_ref().and_then(|o| o.mulligan.clone()))
    })
}

fn normalize_mulligan_sort(sort: MullDeckSort, cols: DrawerCols) -> MullDeckSort {
    match sort {
        MullDeckSort::PersonalKeep if !cols.has_personal => MullDeckSort::Keep,
        MullDeckSort::PersonalImpact if !cols.has_personal => MullDeckSort::Impact,
        MullDeckSort::DrawnWr if !cols.has_drawn => MullDeckSort::Impact,
        MullDeckSort::Sample if !cols.has_sample => MullDeckSort::Impact,
        other => other,
    }
}

/// 舞台几何 + 格内字号倍率。位置先过待回显（[`stage_pos`]：
/// 松手到回显之前用提交值，宿主拒写超时后回到设置值）。首帧前没有设置时 `None`。
fn stage_style(ctx: OverlayCtx, vp: Viewport, el: &web_sys::Element) -> Option<StageStyle> {
    let (saved, font_scale) = ctx.frame.settings.with(|s| {
        s.as_ref().map(|s| {
            // 格内字号 = 字号倍率 × 悬浮层大小；舞台几何仍按 vh 对位游戏换牌卡
            (
                s.overlay_pos_mulligan.clone(),
                overlay_stage_scale(s.overlay_font_scale, s.overlay_scale),
            )
        })
    })?;
    let rect = arena_draft_stage_rect(vp.w, vp.h);
    let saved = stage_pos(el, saved);
    let pos = arena_draft_stage_pos(Some(&saved), &rect, vp.w, vp.h, STAGE_MARGIN);
    Some(StageStyle::new(
        "--mulligan-font-scale",
        font_scale,
        true,
        &rect,
        pos,
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MullDeckSort {
    Keep,
    Impact,
    PersonalKeep,
    PersonalImpact,
    DrawnWr,
    Sample,
    Cost,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MullDeckFilter {
    All,
    Keep,
    Hand,
}

#[inline(never)]
#[expect(
    clippy::too_many_arguments,
    reason = "留牌顶栏同时渲染多维筛选胶囊、样本摘要、旧切片按钮、抽屉开关与关闭按钮"
)]
fn sync_mulligan_bar(
    bar: &Element,
    tr: Tr,
    lang: &str,
    has_deck: bool,
    drawer_open: bool,
    filters: &[MulliganFilterPillVM],
    sample_pill: Option<&str>,
    slice_label: Option<&str>,
    can_toggle_slice: bool,
) {
    let Some(doc) = bar.owner_document() else {
        return;
    };
    let active_act = doc
        .active_element()
        .filter(|el| bar.contains(Some(el)))
        .and_then(|el| el.get_attribute("data-mull-act"));
    bar.set_text_content(None);
    let _dict = tr.tracked();
    if !filters.is_empty() {
        for pill in filters {
            let lbl = ui_text::render(tr, &pill.label, lang);
            if lbl.is_empty() {
                continue;
            }
            let active = pill.active == Some(true);
            let cls = if active {
                "mulligan-slice-pill is-active"
            } else {
                "mulligan-slice-pill"
            };
            if let Some(btn) = dom_text(&doc, "button", cls, &lbl) {
                let _ = btn.set_attribute("type", "button");
                let _ = btn.set_attribute(
                    "data-mull-act",
                    &format!("set:{}:{}", pill.setting_key, pill.next_value),
                );
                let _ = btn.set_attribute("aria-pressed", if active { "true" } else { "false" });
                if let Some(tip_vm) = pill.tip.as_ref() {
                    let tip = ui_text::render(tr, tip_vm, lang);
                    if !tip.is_empty() {
                        dom_tip(&btn, Some(&tip));
                    }
                }
                let _ = bar.append_child(&btn);
            }
        }
    } else if let Some(lbl) = slice_label.filter(|s| !s.is_empty()) {
        if can_toggle_slice {
            if let Some(btn) = dom_text(&doc, "button", "mulligan-slice-pill", lbl) {
                let tip = tr.get("overlay.mullSliceTip");
                let _ = btn.set_attribute("type", "button");
                let _ = btn.set_attribute("data-mull-act", "slice");
                let _ = btn.set_attribute("data-tip", &tip);
                let _ = btn.set_attribute("title", &tip);
                let _ = bar.append_child(&btn);
            }
        } else if let Some(sp) = dom_text(&doc, "span", "mulligan-slice-pill static", lbl) {
            let _ = bar.append_child(&sp);
        }
    }
    if let Some(sample) = sample_pill.filter(|s| !s.is_empty()) {
        if let Some(sp) = dom_text(&doc, "span", "mulligan-sample-pill", sample) {
            let _ = bar.append_child(&sp);
        }
    }
    if has_deck {
        if let Some(btn) = dom_text(
            &doc,
            "button",
            "mulligan-overview-btn",
            &tr.get("overlay.mullDeckOverview"),
        ) {
            let _ = btn.set_attribute("type", "button");
            let _ = btn.set_attribute("data-mull-act", "toggle");
            let _ = btn.set_attribute("aria-expanded", if drawer_open { "true" } else { "false" });
            let _ = btn.set_attribute("aria-controls", "mulligan-deck-drawer");
            let _ = bar.append_child(&btn);
        }
    }
    let close_lbl = tr.get("overlay.mullStageClose");
    if let Some(btn) = dom_text(&doc, "button", "mulligan-close", "×") {
        let _ = btn.set_attribute("type", "button");
        let _ = btn.set_attribute("data-mull-act", "close");
        let _ = btn.set_attribute("aria-label", &close_lbl);
        let _ = btn.set_attribute("title", &close_lbl);
        let _ = bar.append_child(&btn);
    }
    if let Some(act) = active_act {
        if let Some(html) = bar
            .query_selector(&crate::pages::attr_selector("data-mull-act", &act))
            .ok()
            .flatten()
            .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
        {
            crate::pages::focus_no_scroll(&html);
        }
    }
}

fn format_signed_pp(v: f64) -> String {
    let b = crate::pages::to_fixed(v, 1);
    if b.starts_with('-') {
        format!("{b}%")
    } else {
        format!("+{b}%")
    }
}

fn impact_cls(v: Option<f64>) -> &'static str {
    match v {
        Some(x) if x >= 0.8 => "wr-high",
        Some(x) if x <= -0.8 => "wr-low",
        _ => "",
    }
}

fn sort_mulligan_rows(rows: &mut [MulliganDeckRowVM], col: MullDeckSort, desc: bool) {
    crate::pages::sort_by(rows, |a, b| match col {
        MullDeckSort::Cost => {
            let ord = a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name));
            if desc {
                ord.reverse()
            } else {
                ord
            }
        }
        MullDeckSort::Sample => match (a.sample, b.sample) {
            (Some(va), Some(vb)) if desc => vb.cmp(&va),
            (Some(va), Some(vb)) => va.cmp(&vb),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name)),
        },
        _ => {
            let val = |r: &MulliganDeckRowVM| match col {
                MullDeckSort::Keep => r.keep_pct,
                MullDeckSort::Impact => r.wr_impact,
                MullDeckSort::PersonalKeep => r.personal_keep,
                MullDeckSort::PersonalImpact => r.personal_wr_impact,
                MullDeckSort::DrawnWr => r.drawn_wr,
                MullDeckSort::Cost | MullDeckSort::Sample => None,
            };
            match (val(a), val(b)) {
                (Some(va), Some(vb)) if desc => vb.total_cmp(&va),
                (Some(va), Some(vb)) => va.total_cmp(&vb),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (None, None) => a.cost.cmp(&b.cost).then_with(|| a.name.cmp(&b.name)),
            }
        }
    });
}

#[derive(Clone, Copy)]
struct DrawerCols {
    has_personal: bool,
    has_drawn: bool,
    has_sample: bool,
    col_count: usize,
}

fn build_mulligan_drawer_bar(
    doc: &web_sys::Document,
    tr: Tr,
    cur_filter: MullDeckFilter,
    (col, desc): (MullDeckSort, bool),
    cols: DrawerCols,
) -> Option<Element> {
    let bar = dom_el(doc, "div", "mulligan-drawer-bar")?;
    if let Some(filters) = dom_el(doc, "div", "mulligan-drawer-filters") {
        for (mode, act, key) in [
            (MullDeckFilter::All, "filter:all", "overlay.mullFilterAll"),
            (
                MullDeckFilter::Keep,
                "filter:keep",
                "overlay.mullFilterKeep",
            ),
            (
                MullDeckFilter::Hand,
                "filter:hand",
                "overlay.mullFilterHand",
            ),
        ] {
            let active = cur_filter == mode;
            let cls = if active {
                "mulligan-filter-btn active"
            } else {
                "mulligan-filter-btn"
            };
            if let Some(b) = dom_text(doc, "button", cls, &tr.get(key)) {
                let _ = b.set_attribute("type", "button");
                let _ = b.set_attribute("data-mull-act", act);
                let _ = b.set_attribute("aria-pressed", if active { "true" } else { "false" });
                let _ = filters.append_child(&b);
            }
        }
        let _ = bar.append_child(&filters);
    }
    if let Some(sorts) = dom_el(doc, "div", "mulligan-drawer-sorts") {
        let mut sort_items = vec![
            (MullDeckSort::Cost, "sort:cost", "overlay.mullSortCost"),
            (MullDeckSort::Keep, "sort:keep", "overlay.mullSortKeep"),
            (
                MullDeckSort::Impact,
                "sort:impact",
                "overlay.mullSortImpact",
            ),
        ];
        if cols.has_personal {
            sort_items.push((
                MullDeckSort::PersonalKeep,
                "sort:pkeep",
                "overlay.mullSortPersonalKeep",
            ));
            sort_items.push((
                MullDeckSort::PersonalImpact,
                "sort:pimpact",
                "overlay.mullSortPersonalImpact",
            ));
        }
        if cols.has_drawn {
            sort_items.push((
                MullDeckSort::DrawnWr,
                "sort:drawn",
                "overlay.mullSortDrawnWr",
            ));
        }
        if cols.has_sample {
            sort_items.push((
                MullDeckSort::Sample,
                "sort:sample",
                "overlay.mullSortSample",
            ));
        }
        for (target, act, key) in sort_items {
            let active = col == target;
            let arrow = if !active {
                "↕"
            } else if desc {
                "↓"
            } else {
                "↑"
            };
            if let Some(b) = dom_text(doc, "button", "mulligan-sort-btn", &tr.get(key)) {
                let _ = b.set_attribute("type", "button");
                let _ = b.set_attribute("data-mull-act", act);
                let _ = b.set_attribute("aria-pressed", if active { "true" } else { "false" });
                if let Some(sp) = dom_text(doc, "span", "", arrow) {
                    let _ = sp.set_attribute("aria-hidden", "true");
                    let _ = b.append_child(&sp);
                }
                let _ = sorts.append_child(&b);
            }
        }
        let _ = bar.append_child(&sorts);
    }
    Some(bar)
}

fn append_mulligan_drawer_stats(
    doc: &web_sys::Document,
    row_el: &Element,
    r: &MulliganDeckRowVM,
    cols: DrawerCols,
) {
    let Some(tail) = dom_el(doc, "div", "mulligan-drawer-stats") else {
        return;
    };
    let _ = tail.set_attribute("data-cols", &cols.col_count.to_string());
    let keep_s = r.keep_pct.map_or_else(
        || "—".to_owned(),
        |v| format!("{}%", crate::pages::to_fixed(v, 1)),
    );
    let keep_cls = match r.keep_pct {
        Some(v) if v >= 55.0 => "wr-high",
        Some(v) if v <= 45.0 => "wr-low",
        _ => "",
    };
    let imp_s = r.wr_impact.map_or_else(|| "—".to_owned(), format_signed_pp);
    if let Some(k) = dom_text(doc, "span", keep_cls, &keep_s) {
        let _ = tail.append_child(&k);
    }
    if let Some(im) = dom_text(doc, "span", impact_cls(r.wr_impact), &imp_s) {
        let _ = tail.append_child(&im);
    }
    if cols.has_personal {
        let pk_s = r.personal_keep.map_or_else(
            || "—".to_owned(),
            |v| format!("{}%", crate::pages::to_fixed(v, 1)),
        );
        let pi_s = r
            .personal_wr_impact
            .map_or_else(|| "—".to_owned(), format_signed_pp);
        if let Some(pk) = dom_text(doc, "span", "mull-col-personal", &pk_s) {
            let _ = tail.append_child(&pk);
        }
        if let Some(pi) = dom_text(
            doc,
            "span",
            &format!("mull-col-personal {}", impact_cls(r.personal_wr_impact)),
            &pi_s,
        ) {
            let _ = tail.append_child(&pi);
        }
    }
    if cols.has_drawn {
        let dw_s = r.drawn_wr.map_or_else(
            || "—".to_owned(),
            |v| format!("{}%", crate::pages::to_fixed(v, 1)),
        );
        let dw_cls = match r.drawn_wr {
            Some(v) if v >= 54.0 => "wr-high",
            Some(v) if v <= 46.0 => "wr-low",
            _ => "",
        };
        if let Some(dw) = dom_text(doc, "span", dw_cls, &dw_s) {
            let _ = tail.append_child(&dw);
        }
    }
    if cols.has_sample {
        let smp_s = r.sample.map_or_else(|| "—".to_owned(), compact_sample);
        if let Some(smp) = dom_text(doc, "span", "mull-col-sample", &smp_s) {
            let _ = tail.append_child(&smp);
        }
    }
    let _ = row_el.append_child(&tail);
}

#[inline(never)]
fn sync_mulligan_drawer(
    stage: &Element,
    tr: Tr,
    lang: &str,
    open: bool,
    mut rows: Vec<MulliganDeckRowVM>,
    sort: (MullDeckSort, bool),
    cur_filter: MullDeckFilter,
) {
    let (saved_scroll, saved_focus_sel) =
        if let Ok(Some(old)) = stage.query_selector(".mulligan-deck-drawer") {
            let scroll = old
                .query_selector(".mulligan-drawer-list")
                .ok()
                .flatten()
                .map_or(0, |el| el.scroll_top());
            let focus_sel = stage
                .owner_document()
                .and_then(|d| d.active_element())
                .filter(|el| old.contains(Some(el)))
                .and_then(|el| {
                    if let Some(act) = el.get_attribute("data-mull-act") {
                        return Some(crate::pages::attr_selector("data-mull-act", &act));
                    }
                    el.get_attribute("data-card-id").map(|cid| {
                        format!(
                            ".mulligan-deck-row{}",
                            crate::pages::attr_selector("data-card-id", &cid)
                        )
                    })
                });
            old.remove();
            (scroll, focus_sel)
        } else {
            (0, None)
        };
    if !open || rows.is_empty() {
        return;
    }
    let Some(doc) = stage.owner_document() else {
        return;
    };
    let _dict = tr.tracked();
    let has_personal = rows
        .iter()
        .any(|r| r.personal_keep.is_some() || r.personal_wr_impact.is_some());
    let has_drawn = rows.iter().any(|r| r.drawn_wr.is_some());
    let has_sample = rows.iter().any(|r| r.sample.is_some());
    let cols = DrawerCols {
        has_personal,
        has_drawn,
        has_sample,
        col_count: 2
            + usize::from(has_personal) * 2
            + usize::from(has_drawn)
            + usize::from(has_sample),
    };

    let eff_sort = (normalize_mulligan_sort(sort.0, cols), sort.1);
    rows.retain(|r| match cur_filter {
        MullDeckFilter::All => true,
        MullDeckFilter::Keep => r.keep_pct.is_some_and(|k| k >= 55.0),
        MullDeckFilter::Hand => r.in_hand == Some(true) || r.mulliganed == Some(true),
    });
    sort_mulligan_rows(&mut rows, eff_sort.0, eff_sort.1);
    let Some(drawer) = dom_el(&doc, "div", "mulligan-deck-drawer") else {
        return;
    };
    let _ = drawer.set_attribute("id", "mulligan-deck-drawer");
    let _ = drawer.set_attribute("data-card-side", "me");
    let _ = drawer.toggle_attribute_with_force("data-wide", cols.col_count > 3);
    if let Some(bar) = build_mulligan_drawer_bar(&doc, tr, cur_filter, eff_sort, cols) {
        let _ = drawer.append_child(&bar);
    }
    if let Some(list) = dom_el(&doc, "div", "mulligan-drawer-list") {
        let in_hand_lbl = tr.get("overlay.mullInHandTag");
        let swapped_lbl = tr.get("overlay.mullSwappedTag");
        for r in rows {
            let gem_cls = card_row::gem_class(r.rarity.as_deref(), 0, 0);
            let Some(row_el) = dom_card_row(
                &doc,
                "row mulligan-deck-row",
                Some(&r.card_id),
                &gem_cls,
                &r.cost.to_string(),
                &r.name,
                None,
            ) else {
                continue;
            };
            if let Some(tip_vm) = r.tip.as_ref() {
                let tip = ui_text::render(tr, tip_vm, lang);
                if !tip.is_empty() {
                    dom_tip(&row_el, Some(&tip));
                }
            }
            if r.in_hand == Some(true) {
                if let Some(tag) = dom_text(&doc, "span", "mulligan-hand-tag kept", &in_hand_lbl) {
                    let _ = row_el.append_child(&tag);
                }
            } else if r.mulliganed == Some(true) {
                if let Some(tag) = dom_text(&doc, "span", "mulligan-hand-tag swapped", &swapped_lbl)
                {
                    let _ = row_el.append_child(&tag);
                }
            }
            if r.count > 1 {
                if let Some(cnt) = dom_text(&doc, "div", "cnt", &format!("×{}", r.count)) {
                    let _ = row_el.append_child(&cnt);
                }
            }
            append_mulligan_drawer_stats(&doc, &row_el, &r, cols);
            let _ = list.append_child(&row_el);
        }
        let _ = drawer.append_child(&list);
        if saved_scroll > 0 {
            list.set_scroll_top(saved_scroll);
        }
    }
    let _ = stage.append_child(&drawer);
    if saved_scroll > 0 {
        if let Ok(Some(list)) = drawer.query_selector(".mulligan-drawer-list") {
            list.set_scroll_top(saved_scroll);
        }
    }
    if let Some(sel) = saved_focus_sel {
        if let Some(html) = drawer
            .query_selector(&sel)
            .ok()
            .flatten()
            .and_then(|el| el.dyn_into::<web_sys::HtmlElement>().ok())
        {
            crate::pages::focus_no_scroll(&html);
        }
    }
}

fn schedule_mulligan_linger(
    linger_mode: Memo<hm_contract::types::MulliganLingerMode>,
    hovering: RwSignal<bool>,
    lingering: RwSignal<bool>,
    lingered_vm: RwSignal<Option<MulliganStageVM>>,
    linger_timer: StoredValue<Option<crate::timers::Timer>>,
) {
    if let Some(Some(t)) = linger_timer.try_get_value() {
        t.clear();
    }
    linger_timer.try_set_value(None);
    let Some(ms) = linger_duration_ms(linger_mode.get_untracked()) else {
        return;
    };
    let handle = crate::timers::timeout(
        move || {
            if hovering.try_get_untracked().unwrap_or(false) {
                return;
            }
            if crate::overlay::synergy::pool_tooltip::has_pinned_pool() {
                schedule_mulligan_linger(
                    linger_mode,
                    hovering,
                    lingering,
                    lingered_vm,
                    linger_timer,
                );
                return;
            }
            lingering.try_set(false);
            lingered_vm.try_set(None);
        },
        Duration::from_millis(ms),
    );
    linger_timer.try_set_value(handle);
}

/// `#mulligan-stage`：舞台 + 左上角拖柄 + 顶栏控制条（切片切换 + 全卡组留牌一览 + 关闭）+ `#mulligan-options` 评分格 + 全卡组留牌抽屉。
#[component]
pub(crate) fn MulliganStage() -> AnyView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let live_active = stage_live_active(ctx);
    let host_vm = stage_host_vm(ctx);
    let dismissed = RwSignal::new(false);
    let drawer_open = RwSignal::new(false);
    // 默认按胜率影响（wr_impact）降序排列全卡组留牌抽屉，与 Firestone 同口径
    let drawer_sort = RwSignal::new((MullDeckSort::Impact, true));
    let drawer_filter = RwSignal::new(MullDeckFilter::All);
    // 确认留牌后按设置驻留（5s / 10s / 整局持续，鼠标悬停期间暂停倒计时），驻留期继续吃宿主实时切片 VM
    let lingering = RwSignal::new(false);
    let lingered_vm: RwSignal<Option<MulliganStageVM>> = RwSignal::new(None);
    let hovering = RwSignal::new(false);
    let linger_timer: StoredValue<Option<crate::timers::Timer>> = StoredValue::new(None);
    let clear_linger_timer = move || {
        if let Some(Some(t)) = linger_timer.try_get_value() {
            t.clear();
        }
        linger_timer.try_set_value(None);
    };
    let linger_mode = crate::state::memo(move |_| {
        ctx.frame.settings.with(|s| {
            s.as_ref()
                .map(|x| x.mulligan_linger_mode)
                .unwrap_or_default()
        })
    });
    let arm_linger_timer = move || {
        schedule_mulligan_linger(linger_mode, hovering, lingering, lingered_vm, linger_timer);
    };
    on_cleanup(clear_linger_timer);

    // WebView2 切回穿透或窗口失焦时会吞掉 DOM `mouseleave`：借宿主光标离开事件与窗口 blur 兜底释放悬停暂停
    let release_hover = move || {
        if hovering.try_get_untracked().unwrap_or(false) {
            hovering.try_set(false);
            if lingering.try_get_untracked().unwrap_or(false) {
                arm_linger_timer();
            }
        }
    };
    let _blur_listener = window_event_listener_untyped("blur", move |_| release_hover());
    let leave_ev = hm_contract::ipc::events::OVERLAY_CURSOR_LEAVE;
    if let Err(err) =
        crate::bridge::listen_event_with(leave_ev, crate::value_de::val_bool, move |_| {
            release_hover();
        })
    {
        if err != crate::bridge::BridgeError::NoHost {
            dev_warn!("[hm-ui] mulligan {leave_ev}: {err}");
        }
    }

    crate::state::fx(move |prev: Option<String>| {
        let key = ctx
            .frame
            .overlay
            .with(|o| o.as_ref().map(|o| o.match_key.clone()).unwrap_or_default());
        crate::state::on_key_change(prev, key, || {
            dismissed.set(false);
            drawer_open.set(false);
            lingering.set(false);
            lingered_vm.set(None);
            hovering.set(false);
            clear_linger_timer();
        })
    });
    crate::state::fx(
        move |prev: Option<(bool, Option<MulliganStageVM>, MulliganLingerMode)>| {
            let active = live_active.get();
            let cur_vm = host_vm.get();
            let mode = linger_mode.get();
            let can_linger = mode != MulliganLingerMode::Off
                && ctx
                    .frame
                    .game
                    .with(|g| g.as_ref().is_some_and(|g| g.in_game))
                && ctx.frame.overlay.with(|o| {
                    o.as_ref().is_some_and(|o| {
                        o.scene != hm_contract::overlay::OverlayScene::Wait
                            && !o.trackers_in_background
                            && !o.panels.arena_stage
                            && !o.panels.bg
                    })
                });
            if active {
                clear_linger_timer();
                lingering.set(false);
                lingered_vm.set(None);
            } else if can_linger && !dismissed.get_untracked() {
                let mut entered = false;
                let mut prev_mode = None;
                if let Some((was_active, last_vm, old_mode)) = prev {
                    prev_mode = Some(old_mode);
                    if was_active && (last_vm.is_some() || cur_vm.is_some()) {
                        lingering.set(true);
                        lingered_vm.set(last_vm);
                        entered = true;
                    }
                }
                if lingering.get_untracked() {
                    if mode == MulliganLingerMode::Persist {
                        clear_linger_timer();
                    } else if (entered || prev_mode != Some(mode)) && !hovering.get_untracked() {
                        arm_linger_timer();
                    }
                }
            } else {
                clear_linger_timer();
                lingering.set(false);
                lingered_vm.set(None);
            }
            (active, cur_vm, mode)
        },
    );

    let vm = crate::state::memo(move |_| {
        if live_active.get() {
            host_vm.get()
        } else if lingering.get() {
            host_vm.get().or_else(|| lingered_vm.get())
        } else {
            None
        }
    });
    let shown = crate::state::memo(move |_| vm.with(Option::is_some) && !dismissed.get());
    let restore_shown = crate::state::memo(move |_| {
        ctx.solo.is_none() && dismissed.get() && live_active.get() && host_vm.with(Option::is_some)
    });
    let has_deck =
        crate::state::memo(move |_| vm.with(|v| v.as_ref().is_some_and(|v| !v.deck.is_empty())));
    let bar_data = crate::state::memo(move |_| {
        ctx.frame.lang.with(|lang| {
            vm.with(|v| {
                let v = v.as_ref()?;
                let lbl = v.slice.as_ref().map(|t| ui_text::render(tr, t, lang));
                let can_toggle = v.slice_key.is_some() && v.slice_next.is_some();
                let sample = v.sample_pill.as_ref().map(|t| ui_text::render(tr, t, lang));
                Some((lang.clone(), v.filters.clone(), sample, lbl, can_toggle))
            })
        })
    });
    let count = crate::state::memo(move |_| {
        vm.with(|v| {
            v.as_ref()
                .filter(|v| v.miss.is_none())
                .map_or(0, |v| v.cards.len())
        })
    });
    // `data-count` 只在建格子时写，收起后原样留着
    let count_attr = crate::state::memo(move |prev: Option<&Option<String>>| {
        sticky(shown.get(), prev, || Some(count.get().to_string()))
    });
    let cells_memo = crate::state::memo(move |_| {
        ctx.frame.lang.with(|lang| {
            vm.with(|v| {
                let Some(v) = v.as_ref() else {
                    return (Vec::new(), None);
                };
                if let Some(m) = v.miss.as_ref() {
                    return (Vec::new(), Some(ui_text::render(tr, m, lang)));
                }
                let cells = v
                    .cards
                    .iter()
                    .map(|c| cell_data(tr, lang, c, v.with_head))
                    .collect::<Vec<_>>();
                (cells, None)
            })
        })
    });
    let vp = use_viewport();
    let stage_ref = NodeRef::<leptos::html::Div>::new();
    let handle_ref = NodeRef::<leptos::html::Div>::new();
    let bar_ref = NodeRef::<leptos::html::Div>::new();
    let opts_ref = NodeRef::<leptos::html::Div>::new();
    install_stage_style(stage_ref, shown, move |el| stage_style(ctx, vp.get(), el));
    // 独立面板窗用标题栏拖窗口本身，舞台不绑拖拽
    if ctx.solo.is_none() {
        bind_stage_drag(StageKey::Mulligan, stage_ref, handle_ref);
    }
    crate::state::fx(move |_| {
        let hd = has_deck.get();
        let open = drawer_open.get();
        let bd = bar_data.get();
        if let Some(el) = bar_ref.get() {
            let host: Element = el.into();
            if let Some((lang, filters, sample, slice_lbl, can_toggle)) = bd {
                sync_mulligan_bar(
                    &host,
                    tr,
                    &lang,
                    hd,
                    open,
                    &filters,
                    sample.as_deref(),
                    slice_lbl.as_deref(),
                    can_toggle,
                );
            } else {
                sync_mulligan_bar(&host, tr, "zh-CN", hd, open, &[], None, None, false);
            }
        }
    });
    crate::state::fx(move |_| {
        let (cells, miss) = cells_memo.get();
        if let Some(el) = opts_ref.get() {
            let host: Element = el.into();
            sync_mulligan_options(&host, &cells, miss.as_deref());
        }
    });
    crate::state::fx(move |_| {
        let open = shown.get() && drawer_open.get();
        let sort = drawer_sort.get();
        let filt = drawer_filter.get();
        let lang = ctx.frame.lang.get();
        let rows = if open {
            vm.with(|v| v.as_ref().map(|v| v.deck.clone()).unwrap_or_default())
        } else {
            Vec::new()
        };
        if let Some(el) = stage_ref.get() {
            let host: Element = el.into();
            sync_mulligan_drawer(&host, tr, &lang, open, rows, sort, filt);
        }
    });
    let on_stage_click = move |ev: web_sys::MouseEvent| {
        let Some(act) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest("[data-mull-act]").ok().flatten())
            .and_then(|el| el.get_attribute("data-mull-act"))
        else {
            return;
        };
        if let Some(rest) = act.strip_prefix("set:") {
            if let Some((key, next)) = rest.split_once(':') {
                let mut patch = Map::new();
                patch.insert(key.to_owned(), Value::String(next.to_owned()));
                crate::overlay::host::set_setting_detached(patch);
            }
            return;
        }
        match act.as_str() {
            "slice" => {
                if let Some((key, next)) = vm.with_untracked(|v| {
                    let v = v.as_ref()?;
                    Some((v.slice_key.clone()?, v.slice_next.clone()?))
                }) {
                    let mut patch = Map::new();
                    patch.insert(key, Value::String(next));
                    crate::overlay::host::set_setting_detached(patch);
                }
            }
            "toggle" => drawer_open.update(|o| *o = !*o),
            "close" => {
                drawer_open.set(false);
                dismissed.set(true);
                lingering.set(false);
                lingered_vm.set(None);
                hovering.set(false);
                clear_linger_timer();
            }
            "filter:all" => drawer_filter.set(MullDeckFilter::All),
            "filter:keep" => drawer_filter.set(MullDeckFilter::Keep),
            "filter:hand" => drawer_filter.set(MullDeckFilter::Hand),
            "sort:cost" | "sort:keep" | "sort:impact" | "sort:pkeep" | "sort:pimpact"
            | "sort:drawn" | "sort:sample" => {
                let target = match act.as_str() {
                    "sort:cost" => MullDeckSort::Cost,
                    "sort:keep" => MullDeckSort::Keep,
                    "sort:pkeep" => MullDeckSort::PersonalKeep,
                    "sort:pimpact" => MullDeckSort::PersonalImpact,
                    "sort:drawn" => MullDeckSort::DrawnWr,
                    "sort:sample" => MullDeckSort::Sample,
                    _ => MullDeckSort::Impact,
                };
                drawer_sort.update(|(c, d)| {
                    *d = if *c == target {
                        !*d
                    } else {
                        target != MullDeckSort::Cost
                    };
                    *c = target;
                });
            }
            _ => {}
        }
    };

    view! {
        <>
            <div
                id="mulligan-stage"
                class="mulligan-stage"
                class:hidden=move || !shown.get()
                aria-hidden=move || if shown.get() { "false" } else { "true" }
                on:click=on_stage_click
                on:mouseenter=move |_| {
                    hovering.set(true);
                    clear_linger_timer();
                }
                on:mouseleave=move |ev: web_sys::MouseEvent| {
                    if ev
                        .related_target()
                        .and_then(|t| t.dyn_into::<Element>().ok())
                        .is_some_and(|el| el.closest("#hm-pool-tooltip").ok().flatten().is_some())
                    {
                        return;
                    }
                    hovering.set(false);
                    if lingering.get_untracked() {
                        arm_linger_timer();
                    }
                }
                node_ref=stage_ref
            >
                <div
                    class="mulligan-handle"
                    id="mulligan-handle"
                    role="button"
                    tabindex="0"
                    data-i18n-aria="a11y.dragMulliganScores"
                    aria-label=tr.t("a11y.dragMulliganScores")
                    title=tr.t("a11y.dragMulliganScores")
                    node_ref=handle_ref
                >
                    <svg class="ic xs" aria-hidden="true">
                        <use href="#i-drag"></use>
                    </svg>
                    <span class="handle-label" data-i18n="overlay.handleLabel.mulligan" aria-hidden="true">
                        {tr.t("overlay.handleLabel.mulligan")}
                    </span>
                </div>
                <div class="mulligan-bar" node_ref=bar_ref></div>
                <div
                    id="mulligan-options"
                    class="mulligan-options"
                    data-count=move || count_attr.get()
                    node_ref=opts_ref
                ></div>
            </div>
            <button
                type="button"
                id="mulligan-restore-pill"
                class="mulligan-restore-pill"
                class:hidden=move || !restore_shown.get()
                aria-hidden=move || if restore_shown.get() { "false" } else { "true" }
                data-mull-act="restore"
                on:click=move |_| dismissed.set(false)
            >
                {tr.t("overlay.mullStageRestore")}
            </button>
        </>
    }
    .into_any()
}

/* ───────────────────────── 评分格 ───────────────────────── */

/// 一格渲染出的全部文本 / 类名（格级 Memo 的值：相等就不碰 DOM）。
#[derive(Clone, Debug, PartialEq)]
struct CellData {
    /// `mulligan-card-widget`（+ `mull-offer-best`）
    class: &'static str,
    /// 协同高亮锚点（`#mulligan-options` 登记在 `OVERLAY_HOVER_CONTAINERS`）
    card_id: String,
    card_name: String,
    hand_position: Option<i64>,
    /// `data-tip` / `title`
    tip: Option<String>,
    /// 留牌率与留牌胜率都没有：整格不显示，只留格位（没有数值就不出占位）
    empty: bool,
    /// `mulligan-card-badge mull-adv-*`
    badge_class: String,
    advice_shape: Option<&'static str>,
    badge_text: String,
    /// 头行：`Some` = 出头行（有一格有样本量就每格都出）；文本为空 = 本格没有样本量
    head: Option<String>,
    keep_label: String,
    keep_class: &'static str,
    /// 没有留牌率时不出这一行
    keep_text: Option<String>,
    wr_label: String,
    /// 没有留牌胜率时不出这一行
    wr_text: Option<String>,
    impact_label: String,
    wr_impact: Option<String>,
    personal_label: String,
    personal_keep: Option<String>,
}

/// 徽章色类：宿主没给色阶时 `mull-adv-none`。
const fn adv_class(tone: Option<MulliganAdvice>) -> &'static str {
    match tone {
        Some(MulliganAdvice::Keep) => "mull-adv-keep",
        Some(MulliganAdvice::Swap) => "mull-adv-swap",
        Some(MulliganAdvice::Mid) => "mull-adv-mid",
        None => "mull-adv-none",
    }
}

/// 留牌率格的值类：有数值就照常显示（不按样本量置灰），按色阶上正负色。
const fn keep_value_class(tone: Option<MulliganAdvice>) -> &'static str {
    match tone {
        Some(MulliganAdvice::Keep) => "value impact-pos",
        Some(MulliganAdvice::Swap) => "value impact-neg",
        Some(MulliganAdvice::Mid) | None => "value",
    }
}

/// 胜率影响格的值类：带 `+` 号上绿（`impact-pos`）、带 `-` 号上红（`impact-neg`），零值中性。
fn impact_value_class(txt: &str) -> &'static str {
    let t = txt.trim_start();
    if t.starts_with('+') {
        "value impact-pos"
    } else if t.starts_with('-') {
        "value impact-neg"
    } else {
        "value"
    }
}

/// 格根类：建议留 → `mull-offer-best`。
const fn widget_class(tone: Option<MulliganAdvice>) -> &'static str {
    match tone {
        Some(MulliganAdvice::Keep) => "mulligan-card-widget mull-offer-best",
        _ => "mulligan-card-widget",
    }
}

/// 格的悬停提示：宿主整段给好
/// （`MulliganStageCardVM.tip`：卡名，有留牌率时再接「留牌率 / 留牌胜率 + 来源 / 切片注记 · 样本 N」），这里只取词。
fn cell_tip(tr: Tr, lang: &str, c: &MulliganStageCardVM) -> Option<String> {
    c.tip
        .as_ref()
        .map(|t| ui_text::render(tr, t, lang))
        .filter(|s| !s.is_empty())
}

fn cell_data(tr: Tr, lang: &str, c: &MulliganStageCardVM, with_head: bool) -> CellData {
    let tone = c.tone;
    CellData {
        class: widget_class(tone),
        card_id: c.card_id.clone(),
        card_name: c.name.clone(),
        hand_position: c.pos,
        tip: cell_tip(tr, lang, c),
        empty: c.keep_pct.is_none() && c.keep_wr.is_none() && c.personal_keep.is_none(),
        badge_class: format!("mulligan-card-badge {}", adv_class(tone)),
        advice_shape: match tone {
            Some(MulliganAdvice::Keep) => Some("shape good"),
            Some(MulliganAdvice::Swap) => Some("shape bad"),
            Some(MulliganAdvice::Mid) => Some("shape neutral"),
            None => None,
        },
        badge_text: ui_text::render(tr, &c.advice, lang),
        head: with_head.then(|| {
            c.sample
                .as_ref()
                .map(|s| ui_text::render(tr, s, lang))
                .unwrap_or_default()
        }),
        keep_label: tr.get("overlay.mullKeepLabel"),
        keep_class: keep_value_class(tone),
        keep_text: c.keep_pct.map(|_| ui_text::render(tr, &c.keep_text, lang)),
        wr_label: c.wr_label.as_ref().map_or_else(
            || tr.get("overlay.mullWrLabel"),
            |label| ui_text::render(tr, label, lang),
        ),
        wr_text: c.keep_wr.map(|_| ui_text::render(tr, &c.wr_text, lang)),
        impact_label: c.wr_impact_label.as_ref().map_or_else(
            || tr.get("overlay.mullArenaImpactLabel"),
            |label| ui_text::render(tr, label, lang),
        ),
        wr_impact: c
            .wr_impact
            .as_ref()
            .map(|text| ui_text::render(tr, text, lang)),
        personal_label: tr.get("overlay.mullPersonalLabel"),
        personal_keep: c
            .personal_keep
            .as_ref()
            .map(|text| ui_text::render(tr, text, lang)),
    }
}

#[inline(never)]
fn append_mull_stat(
    doc: &web_sys::Document,
    parent: &Element,
    cls: &str,
    label: &str,
    val_cls: &str,
    val: &str,
) {
    let Some(row) = dom_el(doc, "div", cls) else {
        return;
    };
    if let Some(l) = dom_text(doc, "span", "label", label) {
        let _ = row.append_child(&l);
    }
    if let Some(v) = dom_text(doc, "span", val_cls, val) {
        let _ = row.append_child(&v);
    }
    let _ = parent.append_child(&row);
}

#[inline(never)]
fn sync_mulligan_options(host: &Element, cells: &[CellData], miss: Option<&str>) {
    host.set_text_content(None);
    let Some(doc) = host.owner_document() else {
        return;
    };
    if let Some(m) = miss {
        append_miss_chip(&doc, host, m);
        return;
    }
    for c in cells {
        let Some(sec) = dom_el(&doc, "section", c.class) else {
            continue;
        };
        if c.empty {
            let _ = sec.set_attribute("aria-hidden", "true");
            let _ = host.append_child(&sec);
            continue;
        }
        let _ = sec.set_attribute("data-card-side", "me");
        let _ = sec.set_attribute("data-card-zone", "hand");
        if let Some(pos) = c.hand_position {
            let _ = sec.set_attribute("data-hand-position", &pos.to_string());
        }
        let _ = sec.set_attribute("data-card-id", &c.card_id);
        let _ = sec.set_attribute("data-card-name", &c.card_name);
        dom_tip(&sec, c.tip.as_deref());

        let show_badge = !c.badge_text.is_empty();
        let b_cls = if show_badge {
            c.badge_class.clone()
        } else {
            format!("{} mull-badge-placeholder", c.badge_class)
        };
        if let Some(badge) = dom_text(
            &doc,
            "div",
            &b_cls,
            if show_badge { &c.badge_text } else { "\u{a0}" },
        ) {
            if !show_badge {
                let _ = badge.set_attribute("aria-hidden", "true");
            }
            if let Some(s_cls) = c.advice_shape {
                if let Some(sh) = dom_el(&doc, "span", s_cls) {
                    let _ = sh.set_attribute("aria-hidden", "true");
                    let _ = badge.append_child(&sh);
                }
            }
            let _ = sec.append_child(&badge);
        }

        if let Some(stats) = dom_el(&doc, "div", "mulligan-card-stats") {
            if let Some(hd) = &c.head {
                if let Some(h_el) = dom_text(&doc, "div", "mulligan-card-head", hd) {
                    let _ = stats.append_child(&h_el);
                }
            }
            if let Some(txt) = &c.keep_text {
                append_mull_stat(
                    &doc,
                    &stats,
                    "mulligan-stat",
                    &c.keep_label,
                    c.keep_class,
                    txt,
                );
            }
            if let Some(txt) = &c.wr_text {
                append_mull_stat(&doc, &stats, "mulligan-stat", &c.wr_label, "value", txt);
            }
            if let Some(txt) = &c.wr_impact {
                append_mull_stat(
                    &doc,
                    &stats,
                    "mulligan-stat",
                    &c.impact_label,
                    impact_value_class(txt),
                    txt,
                );
            }
            if let Some(txt) = &c.personal_keep {
                append_mull_stat(
                    &doc,
                    &stats,
                    "mulligan-stat mulligan-personal",
                    &c.personal_label,
                    "value",
                    txt,
                );
            }
            let _ = sec.append_child(&stats);
        }
        let _ = host.append_child(&sec);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::UiText;

    fn tr_zh() -> Tr {
        crate::test_support::tr_locale("zh-CN")
    }

    fn sample(n: &str) -> Option<UiText> {
        Some(UiText::with_vars("meta.sampleN", [("n", UiText::raw(n))]))
    }

    #[test]
    fn r7_04_impact_value_class_colors_positive_and_negative() {
        assert_eq!(impact_value_class("+1.4 个百分点"), "value impact-pos");
        assert_eq!(impact_value_class("-0.9 pp"), "value impact-neg");
        assert_eq!(impact_value_class("0.0 pp"), "value");
    }

    /// 三格：数值齐全、样本少（有数值照常显示，不挂 ○、不置灰）、两项都没有。
    fn three_cells() -> [MulliganStageCardVM; 3] {
        let full = MulliganStageCardVM {
            card_id: "CS2_029".to_owned(),
            name: "火球术".to_owned(),
            pos: Some(1),
            keep_pct: Some(70.0),
            keep_wr: Some(55.0),
            tone: Some(MulliganAdvice::Keep),
            advice: UiText::key("overlay.mullAdvKeep"),
            keep_text: UiText::raw("70%"),
            wr_text: UiText::raw("55%"),
            sample: sample("5.2k"),
            ..MulliganStageCardVM::default()
        };
        let low = MulliganStageCardVM {
            card_id: "CS2_033".to_owned(),
            name: "水元素".to_owned(),
            pos: Some(2),
            keep_pct: Some(50.0),
            tone: Some(MulliganAdvice::Mid),
            advice: UiText::key("overlay.mullAdvMid"),
            keep_text: UiText::raw("50%"),
            sample: sample("12"),
            ..MulliganStageCardVM::default()
        };
        let none = MulliganStageCardVM {
            card_id: "LOOT_062".to_owned(),
            name: "狗头人地卜师".to_owned(),
            pos: Some(3),
            ..MulliganStageCardVM::default()
        };
        [full, low, none]
    }

    /// 有数值照常显示、缺的那项不写、两项都没有整格不显示；样本量写进头行（有一格有就每格都出）。
    #[test]
    fn cells_show_known_values_only() {
        let tr = tr_zh();
        let [full, low, none] = three_cells();
        let t = cell_data(tr, "zh-CN", &full, true);
        assert_eq!(t.class, "mulligan-card-widget mull-offer-best");
        assert_eq!(t.badge_class, "mulligan-card-badge mull-adv-keep");
        assert_eq!(t.advice_shape, Some("shape good"));
        assert_eq!(t.badge_text, "建议留");
        assert_eq!(t.head.as_deref(), Some("样本 5.2k"));
        assert_eq!(
            (t.keep_class, t.keep_text.as_deref()),
            ("value impact-pos", Some("70%"))
        );
        assert_eq!(t.wr_text.as_deref(), Some("55%"));
        assert_eq!(
            (t.keep_label.as_str(), t.wr_label.as_str()),
            ("留牌率", "留牌胜率")
        );
        assert!(!t.empty);

        let l = cell_data(tr, "zh-CN", &low, true);
        assert_eq!(l.class, "mulligan-card-widget", "样本少不置灰");
        assert_eq!(l.badge_class, "mulligan-card-badge mull-adv-mid");
        assert_eq!(
            l.advice_shape,
            Some("shape neutral"),
            "均可用中性 ●，不用 ○"
        );
        assert_eq!(l.badge_text, "均可");
        assert_eq!(l.head.as_deref(), Some("样本 12"));
        assert_eq!(
            (l.keep_class, l.keep_text.as_deref()),
            ("value", Some("50%"))
        );
        assert_eq!(l.wr_text, None, "没有留牌胜率不写这一行");

        let n = cell_data(tr, "zh-CN", &none, true);
        assert!(n.empty, "两项都没有：整格不显示");
        assert_eq!((n.keep_text, n.wr_text), (None, None));

        // 没有任何一格有样本量：不出头行
        assert_eq!(cell_data(tr, "zh-CN", &none, false).head, None);
    }

    #[test]
    fn tone_classes_follow_ts_tables() {
        assert_eq!(adv_class(Some(MulliganAdvice::Keep)), "mull-adv-keep");
        assert_eq!(adv_class(Some(MulliganAdvice::Swap)), "mull-adv-swap");
        assert_eq!(adv_class(Some(MulliganAdvice::Mid)), "mull-adv-mid");
        assert_eq!(adv_class(None), "mull-adv-none");
        assert_eq!(
            keep_value_class(Some(MulliganAdvice::Keep)),
            "value impact-pos"
        );
        assert_eq!(
            keep_value_class(Some(MulliganAdvice::Swap)),
            "value impact-neg"
        );
        assert_eq!(keep_value_class(Some(MulliganAdvice::Mid)), "value");
        assert_eq!(keep_value_class(None), "value");
        assert_eq!(
            widget_class(Some(MulliganAdvice::Swap)),
            "mulligan-card-widget",
            "建议换的格不挂推荐"
        );
    }

    /// 格悬停读宿主整段 `MulliganStageCardVM.tip`（卡名 ·
    /// 留牌一句），`data-tip` 与 `title` 同写它；宿主没给（卡名、cardId 与留牌数据全空）或取词后为空时不挂。
    #[test]
    fn cell_tip_reads_the_host_sentence() {
        let tr = tr_zh();
        let [full, ..] = three_cells();
        let titled = MulliganStageCardVM {
            tip: Some(UiText::join(
                vec![
                    UiText::raw("火球术"),
                    UiText::join(
                        vec![
                            UiText::raw("留牌 70% · 留牌胜率 55%"),
                            UiText::raw(" · "),
                            UiText::with_vars("meta.sampleN", [("n", UiText::raw("5200"))]),
                        ],
                        "",
                    ),
                ],
                " · ",
            )),
            ..full.clone()
        };
        let want = "火球术 · 留牌 70% · 留牌胜率 55% · 样本 5200";
        assert_eq!(cell_tip(tr, "zh-CN", &titled).as_deref(), Some(want));
        assert_eq!(
            cell_data(tr, "zh-CN", &titled, true).tip.as_deref(),
            Some(want)
        );
        // 宿主只给卡名（无留牌数据）：原样
        let name_only = MulliganStageCardVM {
            tip: Some(UiText::raw("NEW_001")),
            ..MulliganStageCardVM::default()
        };
        assert_eq!(
            cell_tip(tr, "zh-CN", &name_only).as_deref(),
            Some("NEW_001")
        );
        // 宿主没给：不挂（不再在前端拼卡名）
        assert_eq!(cell_tip(tr, "zh-CN", &full), None);
        let blank = MulliganStageCardVM {
            tip: Some(UiText::raw("")),
            ..MulliganStageCardVM::default()
        };
        assert_eq!(cell_tip(tr, "zh-CN", &blank), None);
    }

    /// 调度舞台的贴牌评分块带 data-card-id，才能成为协同高亮的悬停落点；这里测数据一半：
    /// 每格的 `card_id` 取自宿主那张牌。悬停
    /// 容器表登记 `#mulligan-options` → `.mulligan-card-stats` 由
    /// `geometry::tests::d1_02_hover_containers_hit_blocks_are_in_the_whitelist` 锁。
    /// DOM 一半（格根 section 带 data-card-id、评分块在格根里）由 hm-browser cascade-smoke `A10-W-01` 在真 DOM 里断言。
    #[test]
    fn cell_card_id_is_the_host_card() {
        let tr = tr_zh();
        let ids: Vec<String> = three_cells()
            .iter()
            .map(|c| cell_data(tr, "zh-CN", c, true).card_id)
            .collect();
        assert_eq!(ids, ["CS2_029", "CS2_033", "LOOT_062"]);
    }

    #[test]
    fn r12_p4_01_normalize_mulligan_sort_demotes_missing_columns() {
        let personal_only = DrawerCols {
            has_personal: false,
            has_drawn: false,
            has_sample: true,
            col_count: 3,
        };
        assert_eq!(
            normalize_mulligan_sort(MullDeckSort::PersonalKeep, personal_only),
            MullDeckSort::Keep
        );
        assert_eq!(
            normalize_mulligan_sort(MullDeckSort::PersonalImpact, personal_only),
            MullDeckSort::Impact
        );
        assert_eq!(
            normalize_mulligan_sort(MullDeckSort::DrawnWr, personal_only),
            MullDeckSort::Impact
        );
        assert_eq!(
            normalize_mulligan_sort(MullDeckSort::Sample, personal_only),
            MullDeckSort::Sample
        );
    }
}
