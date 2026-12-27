//! 战场随从登场序贴屏徽章舞台 `#board-play-order`。
//!
//! 只读宿主 `DeckPanelVM.boardStage` 与 `OppPanelVM.sections.playOrder`：在 4:3 棋盘两侧随从槽位上缘居中叠放穿透圆标
//! `1, 2, 3...`，随视口高度等比定位，鼠标完全穿透不拦截客户端点击与悬停。

use std::collections::HashMap;

use hm_contract::deck_panel::{BoardStageSlotVM, BoardStageVM};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::{dom_el, dom_svg_use, dom_text};
use crate::overlay::ctx::use_overlay;
use crate::overlay::geometry::js_round;
use crate::overlay::layout::{px, use_viewport};

/// 4:3 棋盘相邻随从槽中心间距（占视口高度比例）。
const BOARD_SLOT_PITCH_VH: f64 = 0.114;
/// 敌方在场随从槽上缘锚点（占视口高度比例）。
const OPP_ROW_TOP_VH: f64 = 0.305;
/// 我方在场随从槽上缘锚点（占视口高度比例）。
const MINE_ROW_TOP_VH: f64 = 0.485;

/// 计算单个战场槽位徽章在视口中的居中像素坐标 `(cx, cy)`。
pub(super) fn slot_badge_xy(
    inner_w: f64,
    inner_h: f64,
    slots: i64,
    zone_pos: i64,
    mine: bool,
) -> (f64, f64) {
    let w = if inner_w > 1.0 { inner_w } else { 1.0 };
    let h = if inner_h > 1.0 { inner_h } else { 1.0 };
    let n = slots.max(1) as f64;
    let idx = (zone_pos.max(1).min(slots.max(1)) - 1) as f64;
    let offset = (idx - (n - 1.0) * 0.5) * BOARD_SLOT_PITCH_VH * h;
    let cx = js_round(w * 0.5 + offset);
    let cy = js_round(
        if mine {
            MINE_ROW_TOP_VH
        } else {
            OPP_ROW_TOP_VH
        } * h,
    );
    (cx, cy)
}

fn apply_badge_node(
    doc: &web_sys::Document,
    badge: &web_sys::HtmlElement,
    slot: &BoardStageSlotVM,
    slots: i64,
    is_mine: bool,
    inner: (f64, f64),
    hl: bool,
) {
    let (inner_w, inner_h) = inner;
    let mut cls = String::from(if is_mine {
        "bpo-badge mine"
    } else {
        "bpo-badge opp"
    });
    if slot.has_deathrattle {
        cls.push_str(" has-dr");
    }
    if hl {
        cls.push_str(" bpo-hl");
    }
    if badge.class_name() != cls {
        badge.set_class_name(&cls);
    }
    let (cx, cy) = slot_badge_xy(inner_w, inner_h, slots, slot.zone_pos, is_mine);
    let style = badge.style();
    let left_px = px(cx);
    let top_px = px(cy);
    let _ = style.set_property("left", &left_px);
    let _ = style.set_property("top", &top_px);
    let eid_s = slot.entity_id.to_string();
    if badge.get_attribute("data-entity-id").as_deref() != Some(eid_s.as_str()) {
        let _ = badge.set_attribute("data-entity-id", &eid_s);
    }
    let ord_s = slot.order.to_string();
    let dr_s = if slot.has_deathrattle { "1" } else { "0" };
    let need_body = badge.get_attribute("data-play-order").as_deref() != Some(ord_s.as_str())
        || badge.get_attribute("data-dr").as_deref() != Some(dr_s);
    if need_body {
        let _ = badge.set_attribute("data-play-order", &ord_s);
        let _ = badge.set_attribute("data-dr", dr_s);
        badge.set_text_content(None);
        if let Some(num) = dom_text(doc, "span", "bpo-num", &ord_s) {
            let _ = badge.append_child(&num);
        }
        if slot.has_deathrattle {
            if let Some(pip) = dom_el(doc, "span", "bpo-dr") {
                if let Some(svg) = dom_svg_use(doc, "ic", "#i-skull") {
                    let _ = pip.append_child(&svg);
                }
                let _ = badge.append_child(&pip);
            }
        }
    }
}

fn sync_badges(
    host: &web_sys::HtmlElement,
    stage: Option<&BoardStageVM>,
    show_mine: bool,
    show_opp: bool,
    inner_w: f64,
    inner_h: f64,
    hl_entity: Option<i64>,
) {
    let Some(stage) = stage else {
        host.set_text_content(Some(""));
        let _ = host.class_list().add_1("hidden");
        return;
    };
    let mine: &[BoardStageSlotVM] = if show_mine { &stage.mine } else { &[] };
    let opp: &[BoardStageSlotVM] = if show_opp { &stage.opp } else { &[] };
    if mine.is_empty() && opp.is_empty() {
        host.set_text_content(Some(""));
        let _ = host.class_list().add_1("hidden");
        return;
    }
    let _ = host.class_list().remove_1("hidden");
    let Some(doc) = host.owner_document() else {
        return;
    };
    let mut existing: HashMap<i64, web_sys::HtmlElement> = HashMap::new();
    let mut child = host.first_element_child();
    while let Some(el) = child {
        let next = el.next_element_sibling();
        if let Some(eid) = el
            .get_attribute("data-entity-id")
            .and_then(|s| s.parse::<i64>().ok())
        {
            if let Ok(he) = el.dyn_into::<web_sys::HtmlElement>() {
                existing.insert(eid, he);
            }
        } else {
            el.remove();
        }
        child = next;
    }
    for (slot, slots, is_mine) in opp
        .iter()
        .map(|s| (s, stage.opp_slots, false))
        .chain(mine.iter().map(|s| (s, stage.my_slots, true)))
    {
        let hl = hl_entity == Some(slot.entity_id);
        let badge = match existing.remove(&slot.entity_id) {
            Some(b) => b,
            None => {
                let Ok(el) = doc.create_element("span") else {
                    continue;
                };
                let Ok(b) = el.dyn_into::<web_sys::HtmlElement>() else {
                    continue;
                };
                let _ = host.append_child(&b);
                b
            }
        };
        apply_badge_node(&doc, &badge, slot, slots, is_mine, (inner_w, inner_h), hl);
    }
    for (_, stale) in existing {
        stale.remove();
    }
}

/// `#board-play-order`：叠放在棋盘随从槽上缘的登场序圆标（纯穿透层；由 `showBoardPlayOrder` 独立开关控制）。
#[component]
pub(crate) fn BoardPlayOrderStage() -> AnyView {
    let ctx = use_overlay();
    let solo = ctx.solo.is_some();
    let vp = use_viewport();
    let root = NodeRef::<leptos::html::Div>::new();

    type StageCache = (bool, Option<BoardStageVM>, i64, i64);
    crate::state::fx(move |prev: Option<StageCache>| {
        let Some(el) = root.get() else {
            return (false, None, 0, 0);
        };
        if solo {
            el.set_text_content(Some(""));
            let _ = el.class_list().add_1("hidden");
            return (false, None, 0, 0);
        }
        let in_game = ctx
            .frame
            .game
            .with(|g| g.as_ref().is_some_and(|g| g.in_game));
        let (overlay_on, board_po_on) = ctx.frame.settings.with(|s| {
            s.as_ref().map_or((true, true), |x| {
                (x.overlay_enabled, x.show_board_play_order)
            })
        });
        let allow_overlay = ctx.frame.overlay.with(|o| {
            o.as_ref()
                .is_none_or(|ov| !ov.trackers_in_background && !ov.panels.bg)
        });
        let show = in_game && overlay_on && board_po_on && allow_overlay;
        let v = vp.get();
        let stage = ctx
            .frame
            .deck_panel
            .with(|dp| dp.as_ref().and_then(|p| p.board_stage.clone()));
        let key = (show, stage, v.w.round() as i64, v.h.round() as i64);
        if prev.as_ref() != Some(&key) {
            let hl = ctx.ui.bpo_hover_entity.get_untracked();
            sync_badges(&el, key.1.as_ref(), show, show, v.w, v.h, hl);
        }
        key
    });

    crate::state::fx(move |_| {
        let hl = ctx.ui.bpo_hover_entity.get();
        let Some(el) = root.get() else {
            return;
        };
        let mut child = el.first_element_child();
        while let Some(node) = child {
            let matched = hl.is_some_and(|id| {
                node.get_attribute("data-entity-id")
                    .and_then(|s| s.parse::<i64>().ok())
                    == Some(id)
            });
            let cl = node.class_list();
            if matched {
                let _ = cl.add_1("bpo-hl");
            } else {
                let _ = cl.remove_1("bpo-hl");
            }
            child = node.next_element_sibling();
        }
    });

    view! {
        <div id="board-play-order" class="bpo-stage hidden" aria-hidden="true" node_ref=root></div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_badge_centers_single_and_symmetric_multi_minions() {
        let (cx_mid, cy_mine) = slot_badge_xy(1920.0, 1080.0, 1, 1, true);
        assert_eq!(cx_mid, 960.0);
        assert_eq!(cy_mine, js_round(1080.0 * MINE_ROW_TOP_VH));

        let (cx_l, cy_opp) = slot_badge_xy(1920.0, 1080.0, 3, 1, false);
        let (cx_c, _) = slot_badge_xy(1920.0, 1080.0, 3, 2, false);
        let (cx_r, _) = slot_badge_xy(1920.0, 1080.0, 3, 3, false);
        assert_eq!(cx_c, 960.0);
        assert!((960.0 - cx_l - (cx_r - 960.0)).abs() <= 1.0);
        assert!(cy_opp < cy_mine);
    }
}
