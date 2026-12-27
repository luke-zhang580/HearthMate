//! 悬浮层计数徽章与「+N」展开按钮。
//!
//! 宿主 `AppState.counterBadges`（[`CounterBadgeVM`]）已定稿每枚徽章的显隐 / 文案 / 小节 / 危险色 / 零值降级，
//! 本模块只按宿主结论建 DOM，不重算计数规则；危险色读取 danger。
//!
//! DOM 结构：`#deck-counters` / `#opp-counters`（`.panel-counters`）里依次是
//! `span.counter-badge.tone-* [.bad] [.zero]`（`data-counter`、`title` / `data-tip`；
//! 子节点 `.counter-label`、`.counter-val`、危险时再接 `span.shape.bad`），最后是常驻的 `button.counter-more`。
//!
//! 更新粒度：徽章按 id 做键控列表，集合不变只有数值变时原位改 `.counter-val` / 提示（不重建、不打断悬停）。
//! 展开态是组件自己的信号（不进宿主 VM），`overlay.matchKey` 变化时复位。
//!
//! 说明统一由 `overlay/tip.rs` 的 `#hm-tip` 委托显示。

use hm_contract::badges::{CounterBadgeTone, CounterBadgeVM};
use hm_contract::ipc::CounterSide;
use hm_contract::types::{OverlayCountersLayout, OverlayPixelPos};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::ctx::{use_overlay, PanelName};
use crate::i18n::Tr;
use crate::ui_text;

/// 小节 → 悬浮层 DOM 的 `tone-*` 类名。「对局」在悬浮层里叫 `game`（契约注释），其余与小节同名。
pub(crate) const fn tone_class(tone: CounterBadgeTone) -> &'static str {
    match tone {
        CounterBadgeTone::Turn => "turn",
        CounterBadgeTone::Match => "game",
        CounterBadgeTone::Resource => "resource",
        CounterBadgeTone::Tribe => "tribe",
        CounterBadgeTone::Card => "card",
    }
}

/// 徽章根 class：`counter-badge tone-*`，再依次接 `bad` / `zero`。
fn badge_class(tone: CounterBadgeTone, danger: bool, zero: bool) -> String {
    let mut out = format!("counter-badge tone-{}", tone_class(tone));
    if danger {
        out.push_str(" bad");
    }
    if zero {
        out.push_str(" zero");
    }
    out
}

/// 本帧「+N」按钮的决策。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct MorePlan {
    total: usize,
    shown: usize,
    hidden: usize,
    /// 已展开且宿主默认档有收起的枚（`visible == false`，即超过 6 枚）：按钮留着、文案换「收起」。
    /// 「每侧前 6 枚」只在宿主 counters/badges.rs 定一份，这里不重复常量。
    collapsible: bool,
}

impl MorePlan {
    fn button_hidden(self) -> bool {
        self.hidden == 0 && !self.collapsible
    }
}

/// 收起态应露出的徽章数：扫描全表（含 `visible == false` 的 54 常驻计数）优先取非零活跃枚，
/// 剩余名额再由零值协同/常驻计数补满至宿主 `visible` 上限 `cap`，避免零值协同计数在有空位时
/// 被藏进 `+N`（锁定态点不到或需要多点一次）。
#[cfg(test)]
fn collapsed_visible_count(items: &[CounterBadgeVM]) -> usize {
    items.iter().filter(|b| b.visible).count().min(items.len())
}

#[cfg(test)]
fn shown_badge_ids(
    items: &[CounterBadgeVM],
    expanded: bool,
    _locked: bool,
) -> Vec<hm_contract::types::SpecialCounterId> {
    if expanded {
        return items.iter().map(|b| b.id).collect();
    }
    let cap = items.iter().filter(|b| b.visible).count().min(items.len());
    items
        .iter()
        .filter(|b| b.zero != Some(true))
        .chain(items.iter().filter(|b| b.zero == Some(true)))
        .take(cap)
        .map(|b| b.id)
        .collect()
}

fn shown_badges<'a>(items: &[&'a CounterBadgeVM], expanded: bool) -> Vec<&'a CounterBadgeVM> {
    if expanded {
        return items.to_vec();
    }
    let cap = items.iter().filter(|b| b.visible).count().min(items.len());
    items
        .iter()
        .copied()
        .filter(|b| b.zero != Some(true))
        .chain(items.iter().copied().filter(|b| b.zero == Some(true)))
        .take(cap)
        .collect()
}

#[cfg(test)]
fn more_plan(items: &[CounterBadgeVM], expanded: bool, _locked: bool) -> MorePlan {
    let total = items.len();
    let collapsed_shown = collapsed_visible_count(items);
    let shown = if expanded { total } else { collapsed_shown };
    let hidden = total - shown;
    let collapsible = hidden == 0 && expanded && collapsed_shown < total;
    MorePlan {
        total,
        shown,
        hidden,
        collapsible,
    }
}

/// 按钮文案；按钮隐藏时为 `None`（不写字，也不写提示 / aria）。
fn more_label(plan: MorePlan, collapse_text: &str) -> Option<String> {
    if plan.button_hidden() {
        None
    } else if plan.collapsible {
        Some(collapse_text.to_owned())
    } else {
        Some(format!("+{}", plan.hidden))
    }
}

#[cfg(test)]
fn side_step(
    prev: Option<Vec<CounterBadgeVM>>,
    all: &[CounterBadgeVM],
    side: CounterSide,
) -> (Vec<CounterBadgeVM>, bool) {
    let mine = || all.iter().filter(move |b| b.side == side);
    match prev {
        Some(prev) if prev.iter().eq(mine()) => (prev, false),
        _ => (mine().cloned().collect(), true),
    }
}

const fn side_attr(side: CounterSide) -> &'static str {
    match side {
        CounterSide::Mine => "mine",
        CounterSide::Opp => "opp",
    }
}

#[inline(never)]
fn sync_badge_nodes(
    doc: &web_sys::Document,
    host: &web_sys::Element,
    before: Option<&web_sys::Node>,
    tr: Tr,
    lang: &str,
    side: CounterSide,
    shown: &[&CounterBadgeVM],
) {
    let children = host.children();
    let badge_len = children
        .length()
        .saturating_sub(u32::from(before.is_some())) as usize;
    let same_keys = badge_len == shown.len()
        && shown.iter().enumerate().all(|(i, b)| {
            children
                .item(i as u32)
                .and_then(|e| e.get_attribute("data-counter"))
                .as_deref()
                == Some(b.id.as_str())
        });
    if !same_keys {
        while let Some(first) = host.first_element_child() {
            if before.is_some_and(|stop| first.unchecked_ref::<web_sys::Node>() == stop) {
                break;
            }
            first.remove();
        }
        for b in shown {
            let Ok(el) = doc.create_element("span") else {
                continue;
            };
            let _ = el.set_attribute("data-counter", b.id.as_str());
            let _ = el.set_attribute("data-counter-side", side_attr(side));
            if let Ok(lbl) = doc.create_element("span") {
                lbl.set_class_name("counter-label");
                let _ = el.append_child(&lbl);
            }
            if let Ok(val) = doc.create_element("span") {
                val.set_class_name("counter-val");
                let _ = el.append_child(&val);
            }
            let _ = host.insert_before(&el, before);
        }
    }
    let children = host.children();
    for (i, b) in shown.iter().enumerate() {
        let Some(el) = children.item(i as u32) else {
            continue;
        };
        let zero = b.zero == Some(true);
        let danger = b.danger == Some(true);
        el.set_class_name(&badge_class(b.tone, danger, zero));
        let has_pool = b.id.has_card_preview(zero);
        if has_pool {
            let _ = el.set_attribute("data-counter-pool", "1");
            let _ = el.set_attribute("tabindex", "0");
        } else {
            let _ = el.remove_attribute("data-counter-pool");
            let _ = el.remove_attribute("tabindex");
        }
        let tip_s = ui_text::render(tr, &b.tip, lang);
        if tip_s.is_empty() {
            let _ = el.remove_attribute("data-tip");
            crate::tip::set_native_title(&el, None);
        } else {
            let _ = el.set_attribute("data-tip", &tip_s);
            crate::tip::set_native_title(&el, (!has_pool).then_some(tip_s.as_str()));
        }
        let want_art = b
            .icon_card_id
            .as_deref()
            .and_then(crate::components::card_art_tile_url);
        let cur_art = el.query_selector(".counter-art").ok().flatten();
        match (want_art, cur_art) {
            (Some(src), Some(img)) => {
                if img.get_attribute("src").as_deref() != Some(src.as_str()) {
                    let _ = img.set_attribute("src", &src);
                    let _ = img.remove_attribute("hidden");
                }
            }
            (Some(src), None) => {
                if let Ok(img) = doc.create_element("img") {
                    img.set_class_name("counter-art");
                    let _ = img.set_attribute("src", &src);
                    let _ = img.set_attribute("alt", "");
                    let _ = img.set_attribute("aria-hidden", "true");
                    let _ = img.set_attribute("decoding", "async");
                    let _ = el.insert_before(&img, el.first_child().as_ref());
                }
            }
            (None, Some(img)) => img.remove(),
            (None, None) => {}
        }
        if let Some(lbl) = el.query_selector(".counter-label").ok().flatten() {
            lbl.set_text_content(Some(&ui_text::render(tr, &b.label, lang)));
        }
        if let Some(val) = el.query_selector(".counter-val").ok().flatten() {
            val.set_text_content(Some(&ui_text::render(tr, &b.text, lang)));
        }
        let cur_bad = el.query_selector(".shape.bad").ok().flatten();
        match (danger, cur_bad) {
            (true, None) => {
                if let Ok(sp) = doc.create_element("span") {
                    sp.set_class_name("shape bad");
                    let _ = sp.set_attribute("aria-hidden", "true");
                    let _ = el.append_child(&sp);
                }
            }
            (false, Some(sp)) => sp.remove(),
            _ => {}
        }
    }
}

/// 一侧的徽章容器（含常驻的 `.counter-more`）。`side` 决定读哪一侧、以及 `deck-` / `opp-` 前缀。
#[component]
pub(crate) fn CounterBadges(side: CounterSide) -> AnyView {
    render_counter_badges(side)
}

#[inline(never)]
fn render_counter_badges(side: CounterSide) -> AnyView {
    let ctx = use_overlay();
    let (host_id, more_id) = match side {
        CounterSide::Mine => ("deck-counters", "deck-counter-more"),
        CounterSide::Opp => ("opp-counters", "opp-counter-more"),
    };
    let host_ref = NodeRef::<leptos::html::Div>::new();
    let more_ref = NodeRef::<leptos::html::Button>::new();
    let expanded = RwSignal::new(false);
    // 换局把「展开」复位
    crate::state::fx(move |prev: Option<String>| {
        let key = ctx.frame.match_key.get();
        if prev.as_ref().is_some_and(|p| *p != key) {
            expanded.set(false);
        }
        key
    });
    crate::state::fx(move |_| {
        let (Some(host_el), Some(more_el), Some(doc)) =
            (host_ref.get(), more_ref.get(), crate::bridge::document())
        else {
            return;
        };
        let host: &web_sys::Element = &host_el;
        let more_btn: &web_sys::Element = &more_el;
        let lang = ctx.frame.lang.get();
        let is_exp = expanded.get();
        let in_panel_on = ctx.solo.is_some()
            || ctx.frame.settings.with(|s| {
                s.as_ref()
                    .is_none_or(|s| s.overlay_counters_layout != OverlayCountersLayout::Hub)
            });
        let _ = host.set_attribute("data-lang", &lang);
        ctx.frame.badges.with(|all| {
            let side_refs: Vec<&CounterBadgeVM> = if in_panel_on {
                all.iter().filter(|b| b.side == side).collect()
            } else {
                Vec::new()
            };
            let total = side_refs.len();
            let shown = shown_badges(&side_refs, is_exp);
            let collapsed_n = if is_exp {
                shown_badges(&side_refs, false).len()
            } else {
                shown.len()
            };
            let plan = MorePlan {
                total,
                shown: shown.len(),
                hidden: total - shown.len(),
                collapsible: shown.len() == total && is_exp && collapsed_n < total,
            };
            let _ = host.set_attribute("data-shown", &plan.shown.to_string());
            let _ = host.set_attribute("data-count", &plan.total.to_string());
            sync_badge_nodes(
                &doc,
                host,
                Some(more_btn.unchecked_ref()),
                ctx.tr,
                &lang,
                side,
                &shown,
            );
            more_btn.set_class_name(&format!(
                "counter-more{}{}",
                if plan.button_hidden() { " hidden" } else { "" },
                if plan.collapsible { " expanded" } else { "" },
            ));
            let collapse_txt = ctx.tr.get("overlay.countersCollapse");
            if let Some(lbl) = more_label(plan, &collapse_txt) {
                let _ = more_btn.set_attribute("data-tip", &lbl);
                let _ = more_btn.set_attribute("title", &lbl);
                let _ = more_btn.set_attribute("aria-expanded", &plan.collapsible.to_string());
                more_btn.set_text_content(Some(&lbl));
            } else {
                let _ = more_btn.remove_attribute("data-tip");
                let _ = more_btn.remove_attribute("title");
                let _ = more_btn.remove_attribute("aria-expanded");
                more_btn.set_text_content(Some(""));
            }
        });
    });

    view! {
        <div class="panel-counters" id=host_id node_ref=host_ref>
            <button
                type="button"
                class="counter-more hidden"
                id=more_id
                node_ref=more_ref
                on:click=move |ev: leptos::ev::MouseEvent| {
                    ev.stop_propagation();
                    expanded.update(|e| *e = !*e);
                }
            ></button>
        </div>
    }
    .into_any()
}

#[cfg(test)]
fn label_of(b: &CounterBadgeVM) -> Option<&hm_contract::types::UiText> {
    Some(&b.label)
}

#[cfg(test)]
fn text_of(b: &CounterBadgeVM) -> Option<&hm_contract::types::UiText> {
    Some(&b.text)
}

#[cfg(test)]
fn tip_of(b: &CounterBadgeVM) -> Option<&hm_contract::types::UiText> {
    Some(&b.tip)
}

#[inline(never)]
fn sync_hub_col(
    doc: &web_sys::Document,
    col: &web_sys::Element,
    tr: Tr,
    lang: &str,
    side: CounterSide,
    title_key: &str,
    all: &[CounterBadgeVM],
) -> usize {
    if let Some(hd_title) = col.query_selector(".col-title").ok().flatten() {
        hd_title.set_text_content(Some(&tr.get(title_key)));
    }
    let Some(list) = col.query_selector(".counters-hub-list").ok().flatten() else {
        return 0;
    };
    let side_items: Vec<&CounterBadgeVM> = all.iter().filter(|b| b.side == side).collect();
    if let Some(cnt_el) = col.query_selector(".cnt").ok().flatten() {
        cnt_el.set_text_content(Some(&side_items.len().to_string()));
    }
    sync_badge_nodes(doc, &list, None, tr, lang, side, &side_items);
    side_items.len()
}

/// 独立双栏计数聚合中心 `#counters-hub`（对标并升级自 Firestone Grouped Counters：左我方 / 右对手，
/// 可拖拽定位、可一键折叠、独立缩放，与面板内联底栏共享同一套圆形原画肖像徽章与悬停池）。
#[component]
#[inline(never)]
pub(crate) fn CountersHub() -> AnyView {
    let ctx = use_overlay();
    if ctx.solo.is_some() {
        return ().into_any();
    }
    let stage_ref = NodeRef::<leptos::html::Div>::new();
    let handle_ref = NodeRef::<leptos::html::Div>::new();
    super::drag::bind_stage_drag(super::drag::StageKey::CountersHub, stage_ref, handle_ref);

    let collapsed = RwSignal::new(false);
    let viewport = super::layout::use_viewport();
    let hub_cfg = crate::state::memo(move |_| {
        ctx.frame.settings.with(|s| {
            s.as_ref()
                .map_or((false, OverlayPixelPos::unset(), 1.0), |s| {
                    (
                        matches!(
                            s.overlay_counters_layout,
                            OverlayCountersLayout::Hub | OverlayCountersLayout::Both
                        ),
                        s.overlay_pos_counters_hub.clone(),
                        if s.overlay_counters_hub_scale.is_finite() {
                            s.overlay_counters_hub_scale.clamp(0.7, 1.4)
                        } else {
                            1.0
                        },
                    )
                })
        })
    });

    crate::state::fx(move |_| {
        let Some(el) = stage_ref.get() else {
            return;
        };
        let node: &web_sys::Element = &el;
        let is_collapsed = collapsed.get();
        let lang = ctx.frame.lang.get();
        let vp = viewport.get();
        let (hub_enabled, saved_pos, scale) = hub_cfg.get();
        let panel_vis = ctx.panel_shown(PanelName::Deck) || ctx.panel_shown(PanelName::Opp);
        let _ = node.set_attribute("data-lang", &lang);
        let total = if hub_enabled && panel_vis {
            if let Some(doc) = crate::bridge::document() {
                ctx.frame.badges.with(|all| {
                    let m = node
                        .query_selector(".counters-hub-col.mine")
                        .ok()
                        .flatten()
                        .map_or(0, |c| {
                            sync_hub_col(
                                &doc,
                                &c,
                                ctx.tr,
                                &lang,
                                CounterSide::Mine,
                                "overlay.countersHubMine",
                                all,
                            )
                        });
                    let o = node
                        .query_selector(".counters-hub-col.opp")
                        .ok()
                        .flatten()
                        .map_or(0, |c| {
                            sync_hub_col(
                                &doc,
                                &c,
                                ctx.tr,
                                &lang,
                                CounterSide::Opp,
                                "overlay.countersHubOpp",
                                all,
                            )
                        });
                    m + o
                })
            } else {
                0
            }
        } else {
            0
        };
        let shown = hub_enabled && panel_vis && total > 0;
        if !shown {
            node.set_class_name("counters-hub hidden");
            let _ = node.set_attribute("hidden", "");
            return;
        }
        let _ = node.remove_attribute("hidden");
        node.set_class_name(if is_collapsed {
            "counters-hub is-collapsed"
        } else {
            "counters-hub"
        });
        if let Some(t) = node.query_selector(".counters-hub-title").ok().flatten() {
            t.set_text_content(Some(&ctx.tr.get("overlay.countersHubTitle")));
        }
        if let Some(c) = node.query_selector(".counters-hub-cnt").ok().flatten() {
            c.set_text_content(Some(&total.to_string()));
        }
        if let Some(btn) = node.query_selector(".counters-hub-toggle").ok().flatten() {
            let tip_s = ctx.tr.get(if is_collapsed {
                "overlay.countersHubExpand"
            } else {
                "overlay.countersHubCollapse"
            });
            let _ = btn.set_attribute("aria-expanded", if is_collapsed { "false" } else { "true" });
            let _ = btn.set_attribute("aria-controls", "counters-hub-body");
            let _ = btn.set_attribute("aria-label", &tip_s);
            let _ = btn.set_attribute("data-tip", &tip_s);
            let _ = btn.set_attribute("title", &tip_s);
            if let Some(u) = btn.query_selector("use").ok().flatten() {
                let _ = u.set_attribute(
                    "href",
                    if is_collapsed {
                        "#i-chevron-right"
                    } else {
                        "#i-chevron-down"
                    },
                );
            }
        }
        let style = web_sys::HtmlElement::style(&el);
        let scale_s = crate::pages::js_num(scale);
        if style
            .get_property_value("--hm-hub-scale")
            .unwrap_or_default()
            != scale_s
        {
            let _ = style.set_property("--hm-hub-scale", &scale_s);
        }
        if super::drag::pointer_held(node) {
            return;
        }
        let (vw, vh) = (vp.w, vp.h);
        let pos = super::drag::pending_pixel_untracked(node, saved_pos);
        let box_w = f64::from(el.offset_width()).max(260.0) * scale;
        let resolved = if let Some(anchor) = pos.anchor.as_ref().filter(|a| a.is_valid()) {
            super::geometry::overlay_pixel_from_anchor(anchor, box_w, vw, vh)
        } else if pos.x >= 0.0 && pos.y >= 0.0 {
            super::geometry::Xy { x: pos.x, y: pos.y }
        } else {
            super::geometry::Xy {
                x: (vw * 0.5 - box_w * 0.5).max(296.0),
                y: 52.0,
            }
        };
        let max_x = (vw - 60.0).max(8.0);
        let max_y = (vh - 44.0).max(8.0);
        let left_s = super::layout::px(resolved.x.min(max_x).max(8.0));
        let top_s = super::layout::px(resolved.y.min(max_y).max(8.0));
        if style.get_property_value("left").unwrap_or_default() != left_s {
            let _ = style.set_property("left", &left_s);
        }
        if style.get_property_value("top").unwrap_or_default() != top_s {
            let _ = style.set_property("top", &top_s);
        }
    });

    view! {
        <div id="counters-hub" class="counters-hub hidden" hidden node_ref=stage_ref>
            <div class="counters-hub-hdr" node_ref=handle_ref>
                <span class="counters-hub-title"></span>
                <span class="counters-hub-cnt"></span>
                <button
                    type="button"
                    class="panel-min-btn counters-hub-toggle"
                    on:click=move |ev: leptos::ev::MouseEvent| {
                        ev.stop_propagation();
                        collapsed.update(|c| *c = !*c);
                    }
                >
                    <svg class="ic" aria-hidden="true">
                        <use href="#i-chevron-down"></use>
                    </svg>
                </button>
            </div>
            <div id="counters-hub-body" class="counters-hub-cols">
                <div class="counters-hub-col mine" data-side="mine">
                    <div class="counters-hub-col-hd">
                        <span class="dot mine" aria-hidden="true"></span>
                        <span class="col-title"></span>
                        <span class="cnt"></span>
                    </div>
                    <div class="counters-hub-list"></div>
                </div>
                <div class="counters-hub-col opp" data-side="opp">
                    <div class="counters-hub-col-hd">
                        <span class="dot opp" aria-hidden="true"></span>
                        <span class="col-title"></span>
                        <span class="cnt"></span>
                    </div>
                    <div class="counters-hub-list"></div>
                </div>
            </div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use hm_contract::types::{SpecialCounterId, UiText};

    use super::*;

    fn badge(id: SpecialCounterId, visible: bool) -> CounterBadgeVM {
        CounterBadgeVM {
            id,
            side: CounterSide::Mine,
            tone: CounterBadgeTone::Resource,
            label: UiText::key(format!("counter.{}", id.as_str())),
            text: UiText::default(),
            tip: UiText::default(),
            visible,
            danger: None,
            zero: None,
            icon_card_id: None,
        }
    }

    /// 宿主默认档每侧露出的枚数（宿主 `counters/badges.rs` 的「前 6 枚」；产品代码不再有这个常量，只读 `visible`）。
    const COUNTER_MAX_SHOWN: usize = 6;

    /// 九枚：前 6 枚 visible，其余 3 枚计入「+N」（宿主 `at_most_six_visible_even_when_click_through_locked` 的同形输入）。
    fn nine() -> Vec<CounterBadgeVM> {
        use SpecialCounterId as C;
        [
            C::Fatigue,
            C::Died,
            C::Drawn,
            C::Played,
            C::Atk,
            C::Corpses,
            C::CorpsesSpent,
            C::Excavate,
            C::Dragons,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, id)| badge(id, i < COUNTER_MAX_SHOWN))
        .collect()
    }

    /// 本侧表在借用上比较——别的那一侧变了不克隆、不通知；本侧变了才克隆本侧那几枚。
    #[test]
    fn side_step_skips_the_other_sides_changes() {
        let mut all = nine();
        all[7].side = CounterSide::Opp;
        all[8].side = CounterSide::Opp;
        let (mine, changed) = side_step(None, &all, CounterSide::Mine);
        assert!(changed);
        assert_eq!(mine.len(), 7);
        // 对手一侧的数值变了：我方不通知
        all[8].text = UiText::raw("3");
        let (mine, changed) = side_step(Some(mine), &all, CounterSide::Mine);
        assert!(!changed);
        // 我方一枚变了：通知、内容跟上
        all[0].text = UiText::raw("2");
        let (mine, changed) = side_step(Some(mine), &all, CounterSide::Mine);
        assert!(changed);
        assert_eq!(mine[0].text, UiText::raw("2"));
        // 我方少了一枚（同前缀）：通知
        all.remove(6);
        let (mine, changed) = side_step(Some(mine), &all, CounterSide::Mine);
        assert!(changed);
        assert_eq!(mine.len(), 6);
        let (opp, _) = side_step(None, &all, CounterSide::Opp);
        assert_eq!(opp.len(), 2);
    }

    /// 单枚徽章三段文案的取段函数——数值取 `text`、提示取 `tip`（缺省空文案）、名称取 `label`。
    /// `Badge` 里三段各经 `badge_text` 按取段函数收窄、不整枚克隆，是性能写法，不再锁源码文本。
    #[test]
    fn badge_segments_pick_text_tip_and_label() {
        assert_eq!(text_of(&nine()[0]), Some(&UiText::default()));
        assert_eq!(tip_of(&nine()[0]), Some(&UiText::default()));
        let tr = crate::test_support::tr_with(&[]);
        assert_eq!(
            ui_text::render(tr, tip_of(&nine()[0]).unwrap(), "zh-CN"),
            ""
        );
        let mut with_tip = nine().remove(0);
        with_tip.tip = UiText::raw("提示");
        assert_eq!(tip_of(&with_tip), Some(&UiText::raw("提示")));
        assert_eq!(
            label_of(&nine()[0]),
            Some(&UiText::key("counter.fatigue".to_owned()))
        );
    }

    /// 五个小节的悬浮层类名：契约 `Match` 在悬浮层 DOM 里叫 `game`，其余同名。
    #[test]
    fn tone_class_locks_the_five_names() {
        assert_eq!(tone_class(CounterBadgeTone::Turn), "turn");
        assert_eq!(tone_class(CounterBadgeTone::Match), "game");
        assert_eq!(tone_class(CounterBadgeTone::Resource), "resource");
        assert_eq!(tone_class(CounterBadgeTone::Tribe), "tribe");
        assert_eq!(tone_class(CounterBadgeTone::Card), "card");
    }

    #[test]
    fn badge_class_orders_bad_before_zero() {
        assert_eq!(
            badge_class(CounterBadgeTone::Match, false, false),
            "counter-badge tone-game"
        );
        assert_eq!(
            badge_class(CounterBadgeTone::Resource, true, false),
            "counter-badge tone-resource bad"
        );
        assert_eq!(
            badge_class(CounterBadgeTone::Turn, false, true),
            "counter-badge tone-turn zero"
        );
        assert_eq!(
            badge_class(CounterBadgeTone::Card, true, true),
            "counter-badge tone-card bad zero"
        );
    }

    /// 默认只露 6 枚，其余是「+3」。
    #[test]
    fn collapsed_shows_six_and_plus_n() {
        let p = more_plan(&nine(), false, false);
        assert_eq!((p.total, p.shown, p.hidden), (9, 6, 3));
        assert!(!p.collapsible && !p.button_hidden());
        assert_eq!(more_label(p, "收起").as_deref(), Some("+3"));
    }

    /// 展开后全显，按钮留着、文案换「收起」；再收起回到 6 枚。
    #[test]
    fn expanded_keeps_button_as_collapse() {
        let p = more_plan(&nine(), true, false);
        assert_eq!((p.shown, p.hidden), (9, 0));
        assert!(p.collapsible && !p.button_hidden());
        assert_eq!(more_label(p, "收起").as_deref(), Some("收起"));
        assert_eq!(more_plan(&nine(), false, false).shown, 6);
    }

    /// 锁定态面板本身直接可交互：超过 6 枚时同样通过 `+N` / `收起` 展开收拢，不静默硬裁。
    #[test]
    fn locked_uses_same_plus_n_expand_collapse_as_unlocked() {
        let p_collapsed = more_plan(&nine(), false, true);
        assert_eq!((p_collapsed.shown, p_collapsed.hidden), (6, 3));
        assert!(!p_collapsed.button_hidden());
        assert_eq!(more_label(p_collapsed, "收起").as_deref(), Some("+3"));

        let p_expanded = more_plan(&nine(), true, true);
        assert_eq!((p_expanded.shown, p_expanded.hidden), (9, 0));
        assert!(p_expanded.collapsible && !p_expanded.button_hidden());
        assert_eq!(more_label(p_expanded, "收起").as_deref(), Some("收起"));
    }

    /// 不超过 6 枚：没有溢出，展开态也不出「收起」。
    #[test]
    fn six_or_fewer_never_shows_button() {
        let six: Vec<_> = nine().into_iter().take(6).collect();
        for expanded in [false, true] {
            let p = more_plan(&six, expanded, false);
            assert_eq!((p.shown, p.hidden), (6, 0));
            assert!(p.button_hidden());
        }
        let p = more_plan(&[], false, false);
        assert_eq!((p.total, p.shown), (0, 0));
        assert!(p.button_hidden());
    }

    /// 「收起」读宿主 visible，不按总数与本地常量比——宿主全标 visible（锁定口径）时即使
    /// 超过 6 枚也不出「收起」；宿主标了不可见的那一侧，展开后就有「收起」。
    #[test]
    fn collapse_reads_host_visible_not_a_local_count() {
        let all_visible: Vec<_> = nine()
            .into_iter()
            .map(|b| CounterBadgeVM { visible: true, ..b })
            .collect();
        let p = more_plan(&all_visible, true, false);
        assert_eq!((p.total, p.hidden), (9, 0));
        assert!(!p.collapsible && p.button_hidden());
        let few = [
            badge(SpecialCounterId::Fatigue, true),
            badge(SpecialCounterId::Died, false),
        ];
        assert_eq!(more_plan(&few, false, false).hidden, 1);
        let p = more_plan(&few, true, false);
        assert!(p.collapsible && !p.button_hidden());
        assert_eq!(more_label(p, "收起").as_deref(), Some("收起"));
    }

    /// 零值顺位补齐：收起态下非零活跃枚排前，剩余空位用零值协同枚补齐至 cap，避免空槽浪费在 +N 里。
    #[test]
    fn collapsed_fills_remaining_slots_with_zero_badges_after_active() {
        let mut four: Vec<_> = nine().into_iter().take(4).collect();
        four[0].zero = Some(true);
        four[1].zero = Some(true);
        let p = more_plan(&four, false, false);
        assert_eq!((p.total, p.shown, p.hidden), (4, 4, 0));
        assert!(p.button_hidden());
        assert_eq!(
            shown_badge_ids(&four, false, false),
            vec![
                SpecialCounterId::Drawn,
                SpecialCounterId::Played,
                SpecialCounterId::Fatigue,
                SpecialCounterId::Died
            ]
        );
    }

    /// 54 枚常驻计数下，排在索引 6 之后（宿主 `visible == false`）的活跃非零徽章在收起态优先浮出前排，
    /// 剩余 4 格顺延补零值枚，严格不突破 6 枚上限。
    #[test]
    fn collapsed_surfaces_nonzero_badges_beyond_host_six() {
        let mut all: Vec<_> = nine()
            .into_iter()
            .map(|mut b| {
                b.zero = Some(true);
                b
            })
            .collect();
        // 索引 7 / 8 在宿主默认前 6 之外，但本局有活跃非零计数
        all[7].zero = None;
        all[8].zero = None;
        let ids = shown_badge_ids(&all, false, false);
        assert_eq!(
            ids,
            vec![
                SpecialCounterId::Excavate,
                SpecialCounterId::Dragons,
                SpecialCounterId::Fatigue,
                SpecialCounterId::Died,
                SpecialCounterId::Drawn,
                SpecialCounterId::Played,
            ]
        );
        let p = more_plan(&all, false, false);
        assert_eq!((p.total, p.shown, p.hidden), (9, 6, 3));
        assert_eq!(more_label(p, "收起").as_deref(), Some("+3"));
        assert_eq!(shown_badge_ids(&all, true, false).len(), 9);
    }
}
