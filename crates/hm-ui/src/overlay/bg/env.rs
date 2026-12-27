//! 战棋主区的环境区与生命曲线（命令式 DOM 渲染，保持与原 DOM 结构与属性 100% 一致）。

use hm_contract::bg_panel::{BgEnvVM, BgHpCurveVM, BgShopChipVM, BgTribesVM};
use hm_contract::types::BgCardRefVM;
use leptos::prelude::*;
use web_sys::{Document, Element};

use super::{apply_tip, kv_tip, opt, ui};
use crate::overlay::ctx::{use_overlay, OverlayCtx};
use crate::overlay::dom::{dom_el, dom_text, dom_tip, sync_attr, sync_text, SVG_NS};

/// 商店 chip 以 `bg-env-trinket` 为基础类，补三连时加 `want`，命中置顶时加 `pinned`。
const fn shop_chip_class(want: bool, pinned: bool) -> &'static str {
    match (want, pinned) {
        (false, false) => "bg-env-trinket",
        (true, false) => "bg-env-trinket want",
        (false, true) => "bg-env-trinket pinned",
        (true, true) => "bg-env-trinket want pinned",
    }
}

#[inline(never)]
fn append_ref_chips(doc: &Document, parent: &Element, list: &[BgCardRefVM]) {
    for c in list {
        let Some(sp) = dom_text(doc, "span", "bg-env-trinket", &c.name) else {
            continue;
        };
        if !c.card_id.is_empty() {
            let _ = sp.set_attribute("data-card-id", &c.card_id);
        }
        dom_tip(&sp, opt(c.name.clone()).as_deref());
        let _ = parent.append_child(&sp);
    }
}

#[inline(never)]
fn append_tribes_row(doc: &Document, parent: &Element, ctx: OverlayCtx, t: &BgTribesVM) {
    let tip = t.tip.as_ref().and_then(|x| opt(ui(ctx, x)));
    let cls = if t.approx {
        "bg-chip bg-env-races bg-env-tribes approx"
    } else {
        "bg-chip bg-env-races bg-env-tribes"
    };
    let Some(row) = dom_el(doc, "div", cls) else {
        return;
    };
    dom_tip(&row, tip.as_deref());
    if let Some(lbl) = dom_text(doc, "span", "bg-env-label", &ui(ctx, &t.label)) {
        dom_tip(&lbl, tip.as_deref());
        let _ = row.append_child(&lbl);
    }
    for c in &t.races {
        if let Some(sp) = dom_text(doc, "span", "bg-env-race-chip", &ui(ctx, &c.text)) {
            let _ = row.append_child(&sp);
        }
    }
    let _ = parent.append_child(&row);
}

#[inline(never)]
fn append_shop_row(doc: &Document, parent: &Element, ctx: OverlayCtx, list: &[BgShopChipVM]) {
    let Some(row) = dom_el(doc, "div", "bg-chip bg-env-triples") else {
        return;
    };
    if let Some(lbl) = dom_text(doc, "span", "bg-env-label", &ctx.tr.get("bg.shop")) {
        let _ = row.append_child(&lbl);
    }
    for c in list {
        let base = shop_chip_class(c.want, c.pin.is_some() || c.golden == Some(true));
        let cls = if c.suggested == Some(true) {
            format!("{base} suggested")
        } else {
            base.to_owned()
        };
        let Some(sp) = dom_text(doc, "span", &cls, &c.name) else {
            continue;
        };
        if !c.card_id.is_empty() {
            let _ = sp.set_attribute("data-card-id", &c.card_id);
        }
        let tip = c.tip.as_ref().and_then(|t| opt(ui(ctx, t)));
        dom_tip(&sp, tip.as_deref());
        let _ = row.append_child(&sp);
    }
    let _ = parent.append_child(&row);
}

#[inline(never)]
fn render_env(host: &Element, ctx: OverlayCtx, env: Option<&BgEnvVM>) {
    host.set_text_content(None);
    let Some(env) = env else { return };
    let Some(doc) = host.owner_document() else {
        return;
    };
    let Some(root) = dom_el(&doc, "div", "bg-env") else {
        return;
    };
    let tr = ctx.tr;
    ctx.frame.bg.with(|bg| {
        if let Some(bg) = bg.as_ref() {
            if let Some(a) = bg.anomaly.as_ref() {
                if let Some(row) = dom_el(&doc, "div", "bg-chip bg-env-anomaly") {
                    if !a.card_id.is_empty() {
                        let _ = row.set_attribute("data-card-id", &a.card_id);
                    }
                    if let Some(lbl) = dom_text(&doc, "span", "bg-env-label", &tr.get("bg.anomaly"))
                    {
                        let _ = row.append_child(&lbl);
                    }
                    if let Some(nm) = dom_text(&doc, "span", "name", &a.name) {
                        let _ = row.append_child(&nm);
                    }
                    let _ = root.append_child(&row);
                }
            }
            if let Some(list) = bg.my_trinkets.as_ref().filter(|l| !l.is_empty()) {
                if let Some(row) = dom_el(&doc, "div", "bg-chip bg-env-trinkets") {
                    if let Some(lbl) =
                        dom_text(&doc, "span", "bg-env-label", &tr.get("bg.trinkets"))
                    {
                        let _ = row.append_child(&lbl);
                    }
                    append_ref_chips(&doc, &row, list);
                    let _ = root.append_child(&row);
                }
            }
        }
    });
    if let Some(t) = env.tribes.as_ref() {
        append_tribes_row(&doc, &root, ctx, t);
    }
    ctx.frame.bg.with(|bg| {
        if let Some(list) = bg
            .as_ref()
            .and_then(|b| b.triples_near.as_ref())
            .filter(|l| !l.is_empty())
        {
            if let Some(row) = dom_el(&doc, "div", "bg-chip bg-env-triples") {
                let hint = opt(tr.get("bg.tripleNearHint"));
                dom_tip(&row, hint.as_deref());
                if let Some(lbl) = dom_text(&doc, "span", "bg-env-label", &tr.get("bg.tripleNear"))
                {
                    dom_tip(&lbl, hint.as_deref());
                    let _ = row.append_child(&lbl);
                }
                append_ref_chips(&doc, &row, list);
                let _ = root.append_child(&row);
            }
        }
    });
    if !env.shop.is_empty() {
        append_shop_row(&doc, &root, ctx, &env.shop);
    }
    if let Some(m) = env.opp_mmr.as_ref() {
        if let Some(row) = dom_text(&doc, "div", "bg-chip bg-env-races bg-env-text", &ui(ctx, m)) {
            let _ = root.append_child(&row);
        }
    }
    let _ = host.append_child(&root);
}

/// `.bg-env`：宿主判定环境区该出时才建。
#[component]
pub(super) fn EnvRow() -> AnyView {
    let ctx = use_overlay();
    let host = NodeRef::<leptos::html::Div>::new();
    crate::state::fx(move |_| {
        let _dict = ctx.tr.tracked();
        let Some(el) = host.get() else { return };
        let host_el: &Element = el.as_ref();
        ctx.frame.bg_panel.with(|p| {
            render_env(host_el, ctx, p.as_ref().and_then(|p| p.env.as_ref()));
        });
    });
    view! { <div style="display:contents" node_ref=host></div> }.into_any()
}

/* ───────────────────────── 生命曲线 ───────────────────────── */

#[inline(never)]
fn render_hp_curve(host: &Element, ctx: OverlayCtx, curve: Option<&BgHpCurveVM>) {
    let Some(c) = curve else {
        host.set_text_content(None);
        return;
    };
    let Some(doc) = host.owner_document() else {
        return;
    };
    let has_opp = c.opp_points.is_some();
    let existing = host.first_element_child();
    let same_shape = existing
        .as_ref()
        .is_some_and(|el| el.has_attribute("data-has-opp") == has_opp);
    let root = if same_shape {
        existing.unwrap_or_else(|| unreachable!())
    } else {
        host.set_text_content(None);
        let Some(r) = dom_el(&doc, "div", "bg-hp-curve") else {
            return;
        };
        if has_opp {
            let _ = r.set_attribute("data-has-opp", "1");
        }
        if let Ok(svg) = doc.create_element_ns(Some(SVG_NS), "svg") {
            let _ = svg.set_attribute("class", "bg-hp-plot");
            let _ = svg.set_attribute("viewBox", "0 0 100 28");
            let _ = svg.set_attribute("preserveAspectRatio", "none");
            let _ = svg.set_attribute("aria-hidden", "true");
            if has_opp {
                if let Ok(p) = doc.create_element_ns(Some(SVG_NS), "polyline") {
                    let _ = p.set_attribute("class", "opp");
                    let _ = svg.append_child(&p);
                }
            }
            if let Ok(p) = doc.create_element_ns(Some(SVG_NS), "polyline") {
                let _ = p.set_attribute("class", "me");
                let _ = svg.append_child(&p);
            }
            let _ = r.append_child(&svg);
        }
        if let Some(leg) = dom_el(&doc, "div", "bg-hp-legend") {
            for (cls, on) in [("bg-hp-key k-me", true), ("bg-hp-key k-opp", has_opp)] {
                if !on {
                    continue;
                }
                if let Some(key) = dom_el(&doc, "span", cls) {
                    if let Some(ic) = dom_el(&doc, "i", "") {
                        let _ = ic.set_attribute("aria-hidden", "true");
                        let _ = key.append_child(&ic);
                    }
                    if let Some(sp) = dom_el(&doc, "span", "") {
                        let _ = key.append_child(&sp);
                    }
                    let _ = leg.append_child(&key);
                }
            }
            let _ = r.append_child(&leg);
        }
        let _ = host.append_child(&r);
        r
    };
    let tip = kv_tip(ctx, &c.tip);
    apply_tip(&root, &tip);
    if let Some(me) = root.query_selector("polyline.me").ok().flatten() {
        sync_attr(&me, "points", Some(&c.mine_points));
    }
    if let Some(opp_pts) = c.opp_points.as_deref() {
        if let Some(opp) = root.query_selector("polyline.opp").ok().flatten() {
            sync_attr(&opp, "points", Some(opp_pts));
        }
    }
    if let Some(sp) = root.query_selector(".k-me > span").ok().flatten() {
        sync_text(&sp, &ui(ctx, &c.mine_legend));
    }
    if let Some(opp_leg) = c.opp_legend.as_ref() {
        if let Some(sp) = root.query_selector(".k-opp > span").ok().flatten() {
            sync_text(&sp, &ui(ctx, opp_leg));
        }
    }
}

/// 生命曲线行 `.bg-hp-curve`：原位更新折线与图例文本。
#[component]
pub(super) fn HpCurveRow() -> AnyView {
    let ctx = use_overlay();
    let host = NodeRef::<leptos::html::Div>::new();
    crate::state::fx(move |_| {
        let _dict = ctx.tr.tracked();
        let Some(el) = host.get() else { return };
        let host_el: &Element = el.as_ref();
        ctx.frame.bg_panel.with(|p| {
            render_hp_curve(host_el, ctx, p.as_ref().and_then(|p| p.hp_curve.as_ref()));
        });
    });
    view! { <div style="display:contents" node_ref=host></div> }.into_any()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shop_chip_classes_follow_ts_order() {
        assert_eq!(shop_chip_class(false, false), "bg-env-trinket");
        assert_eq!(shop_chip_class(true, false), "bg-env-trinket want");
        assert_eq!(shop_chip_class(false, true), "bg-env-trinket pinned");
        assert_eq!(shop_chip_class(true, true), "bg-env-trinket want pinned");
    }
}
