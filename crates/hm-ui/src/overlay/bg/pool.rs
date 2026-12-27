//! 战棋随从池 `#bg-pool-host`（命令式 DOM 渲染，保卡图懒加载与右键/点击置顶完全等价）。

use hm_contract::bg::BG_POOL_MECHANICS;
use hm_contract::bg_panel::{
    bg_pool_effective_race, bg_pool_race_matches, BgPanelVM, BgPinKind, BgPoolPanelVM, BgRaceChipVM,
};
use hm_contract::types::{BgPoolMinionVM, BgPoolVM};
use leptos::prelude::*;
use wasm_bindgen::JsCast;
use web_sys::{Document, Element, HtmlElement};

use super::{chev_href, key_activate, opt, pins, pressed, tiles, ui, BgView};
use crate::i18n::Tr;
use crate::overlay::ctx::{use_overlay, OverlayCtx, PanelName};
use crate::overlay::dom::{dom_el, dom_svg_use, dom_text, dom_tip};

fn race_is_stale(selected: Option<&str>, races: &[BgRaceChipVM]) -> bool {
    selected.is_some_and(|r| !r.is_empty() && r != "ALL")
        && bg_pool_effective_race(selected, races).is_none()
}

#[cfg(target_arch = "wasm32")]
fn lower_case(text: &str) -> String {
    if text.is_ascii() {
        text.to_ascii_lowercase()
    } else {
        js_sys::JsString::from(text).to_lower_case().into()
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn lower_case(text: &str) -> String {
    text.to_lowercase()
}

#[derive(Default, PartialEq, Eq)]
struct PoolFilter {
    race: Option<String>,
    mechanic: Option<&'static str>,
    query: String,
}

impl PoolFilter {
    fn matches(&self, card: &BgPoolMinionVM) -> bool {
        bg_pool_race_matches(card, self.race.as_deref())
            && self
                .mechanic
                .is_none_or(|key| card.mechanics.iter().any(|tag| tag == key))
            && (self.query.is_empty()
                || lower_case(&card.name).contains(&self.query)
                || card.card_id.to_ascii_lowercase().contains(&self.query))
    }
}

fn visible_tiers(pool: &BgPoolVM, filter: &PoolFilter) -> Vec<(usize, i64, usize)> {
    pool.tiers
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let n = t.minions.iter().filter(|m| filter.matches(m)).count();
            (n > 0).then_some((i, t.tier, n))
        })
        .collect()
}

fn tier_card_ids(pool: Option<&BgPoolVM>, index: usize, filter: &PoolFilter) -> Vec<String> {
    pool.and_then(|p| p.tiers.get(index))
        .map(|t| {
            t.minions
                .iter()
                .filter(|m| filter.matches(m))
                .map(|m| m.card_id.clone())
                .collect()
        })
        .unwrap_or_default()
}

const fn chip_class(active: bool, pinned: bool) -> &'static str {
    match (active, pinned) {
        (false, false) => "bg-pool-chip",
        (true, false) => "bg-pool-chip active",
        (false, true) => "bg-pool-chip pinned",
        (true, true) => "bg-pool-chip active pinned",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct PoolMinion {
    name: String,
    remaining: Option<i64>,
    seen: Option<i64>,
}

fn find_minion(pool: Option<&BgPoolVM>, tier: i64, card_id: &str) -> Option<PoolMinion> {
    let pool = pool?;
    let in_tier = pool
        .tiers
        .iter()
        .filter(|t| t.tier == tier)
        .flat_map(|t| t.minions.iter());
    let anywhere = pool.tiers.iter().flat_map(|t| t.minions.iter());
    in_tier
        .chain(anywhere)
        .find(|m| m.card_id == card_id)
        .map(|m| PoolMinion {
            name: m.name.clone(),
            remaining: m.remaining,
            seen: m.seen,
        })
}

fn pin_flags(pool: Option<&BgPoolPanelVM>, card_id: &str) -> (bool, bool) {
    pool.map_or((false, false), |p| {
        (
            p.pinned_rows.iter().any(|id| id == card_id),
            p.pinned_minions.iter().any(|id| id == card_id),
        )
    })
}

fn pool_left(tr: Tr, m: &PoolMinion) -> String {
    m.remaining
        .map(|n| {
            let seen = m.seen.unwrap_or(0);
            tr.fmt(
                "overlay.bgPoolLeft",
                &[
                    ("k", (n + seen).to_string().as_str()),
                    ("n", n.to_string().as_str()),
                    ("seen", seen.to_string().as_str()),
                ],
            )
        })
        .unwrap_or_default()
}

const fn row_class(pinned: bool) -> &'static str {
    if pinned {
        "row pinned"
    } else {
        "row"
    }
}

const fn pin_class(on: bool) -> &'static str {
    if on {
        "bg-pin on"
    } else {
        "bg-pin"
    }
}

/// 卸下旧随从池行前先注销 IntersectionObserver，确保不残留已脱离文档的观察目标。
#[inline(never)]
fn forget_pool_rows(root: &Element) {
    if let Ok(list) = root.query_selector_all(".row[data-card-id]") {
        for i in 0..list.length() {
            if let Some(el) = list.item(i).and_then(|n| n.dyn_into::<HtmlElement>().ok()) {
                tiles::forget(&el);
            }
        }
    }
}

#[inline(never)]
fn append_toggle_head(
    doc: &Document,
    parent: &Element,
    cls: &str,
    collapsed: bool,
    label_text: &str,
    tip: Option<&str>,
    tier_toggle: Option<i64>,
) {
    let Some(el) = dom_el(doc, "div", cls) else {
        return;
    };
    let _ = el.set_attribute("style", "cursor:pointer");
    let _ = el.set_attribute("tabindex", "0");
    let _ = el.set_attribute("role", "button");
    if let Some(t) = tier_toggle {
        let _ = el.set_attribute("data-tier-toggle", &t.to_string());
    }
    if let Some(svg) = dom_svg_use(doc, "ic chev", chev_href(collapsed)) {
        let _ = el.append_child(&svg);
    }
    if let Some(lbl) = dom_text(doc, "span", "sep-label", label_text) {
        dom_tip(&lbl, tip);
        let _ = el.append_child(&lbl);
    }
    let _ = parent.append_child(&el);
}

#[inline(never)]
fn append_pool_row(
    doc: &Document,
    parent: &Element,
    tr: Tr,
    pool: &BgPoolVM,
    pool_panel: &BgPoolPanelVM,
    tier: i64,
    card_id: &str,
) {
    let minion = find_minion(Some(pool), tier, card_id);
    let (row_pinned, btn_pinned) = pin_flags(Some(pool_panel), card_id);
    let Some(row) = dom_el(doc, "div", row_class(row_pinned)) else {
        return;
    };
    if !card_id.is_empty() {
        let _ = row.set_attribute("data-card-id", card_id);
    }
    if let Some(shade) = dom_el(doc, "div", "shade") {
        let _ = row.append_child(&shade);
    }
    if let Some(gem) = dom_text(doc, "div", "gem", &tier.to_string()) {
        let _ = row.append_child(&gem);
    }
    let name_str = minion.as_ref().map(|m| m.name.as_str()).unwrap_or("");
    if let Some(name_el) = dom_el(doc, "div", "name") {
        if !name_str.is_empty() {
            dom_tip(&name_el, Some(name_str));
        }
        let _ = name_el.set_attribute("data-tip-overflow", "");
        if let Some(sp) = dom_text(doc, "span", "", name_str) {
            let _ = name_el.append_child(&sp);
        }
        let _ = row.append_child(&name_el);
    }
    let right = minion
        .as_ref()
        .map(|m| pool_left(tr, m))
        .unwrap_or_default();
    if let Some(cnt) = dom_text(doc, "div", "cnt", &right) {
        let _ = row.append_child(&cnt);
    }
    let pin_label = tr.get(if btn_pinned {
        "bg.pin.unpin"
    } else {
        "bg.pin.pin"
    });
    if let Some(btn) = dom_el(doc, "button", pin_class(btn_pinned)) {
        let _ = btn.set_attribute("type", "button");
        let _ = btn.set_attribute("aria-pressed", pressed(btn_pinned));
        let _ = btn.set_attribute("aria-label", &pin_label);
        dom_tip(&btn, Some(&pin_label));
        if let Some(svg) = dom_svg_use(doc, "ic xs", "#i-pin") {
            let _ = btn.append_child(&svg);
        }
        let _ = row.append_child(&btn);
    }
    let _ = parent.append_child(&row);
    if !card_id.is_empty() {
        if let Ok(he) = row.dyn_into::<HtmlElement>() {
            tiles::prepare(&he, card_id);
        }
    }
}

#[inline(never)]
#[expect(
    clippy::too_many_arguments,
    reason = "命令式随从池顶栏与控制区聚合当前池、筛选与折叠状态"
)]
fn render_pool_top(
    doc: &Document,
    top_el: &Element,
    ctx: OverlayCtx,
    st: BgView,
    pool: &BgPoolVM,
    panel: &BgPanelVM,
    pool_panel: &BgPoolPanelVM,
    effective: Option<&str>,
    mech_options: &[(&'static str, &'static str)],
    mech_expanded: bool,
    collapsed: bool,
    peek_tier: Option<i64>,
    open_tiers: &[i64],
) {
    top_el.set_text_content(None);
    let tr = ctx.tr;
    let basis = opt(tr.get("overlay.bgPoolBasis"));
    append_toggle_head(
        doc,
        top_el,
        "sep bg-pool-head",
        collapsed,
        &tr.get("overlay.bgPool"),
        basis.as_deref(),
        None,
    );

    // 快捷等级条
    if let Some(bar) = dom_el(doc, "div", "bg-quick-tiers") {
        let cur = ctx.frame.bg.with(|b| {
            b.as_ref()?
                .heroes
                .iter()
                .find(|h| h.is_mine == Some(true))
                .and_then(|h| h.tech_level)
        });
        for t in pool.tiers.iter().map(|t| t.tier) {
            let active = if collapsed {
                peek_tier == Some(t)
            } else {
                open_tiers.contains(&t)
            };
            if let Some(btn) = dom_text(
                doc,
                "button",
                chip_class(active, cur == Some(t)),
                &format!("T{t}"),
            ) {
                let _ = btn.set_attribute("type", "button");
                let _ = btn.set_attribute("data-bg-tier", &t.to_string());
                let _ = bar.append_child(&btn);
            }
        }
        let _ = top_el.append_child(&bar);
    }

    if collapsed {
        return;
    }

    // 种族 chips
    if let Some(chips) = dom_el(doc, "div", "bg-pool-chips") {
        if let Some(all_btn) = dom_text(
            doc,
            "button",
            chip_class(effective.is_none(), false),
            &tr.get("race.ALL"),
        ) {
            let _ = all_btn.set_attribute("type", "button");
            let _ = all_btn.set_attribute("data-bg-race", "ALL");
            let _ = chips.append_child(&all_btn);
        }
        for chip in &pool_panel.races {
            let active = effective == Some(chip.race.as_str());
            if let Some(btn) = dom_text(
                doc,
                "button",
                chip_class(active, chip.pinned),
                &ui(ctx, &chip.text),
            ) {
                let _ = btn.set_attribute("type", "button");
                let _ = btn.set_attribute("data-bg-race", &chip.race);
                let _ = chips.append_child(&btn);
            }
        }
        let _ = top_el.append_child(&chips);
    }

    // 机制筛选
    if !mech_options.is_empty() {
        let selected = st.pool_mechanic.get_untracked();
        let label_key = selected
            .and_then(|sel| {
                mech_options
                    .iter()
                    .find(|(k, _)| *k == sel)
                    .map(|(_, l)| *l)
            })
            .unwrap_or("bg.pool.mechanics");
        if let Some(btn) = dom_text(
            doc,
            "button",
            chip_class(selected.is_some(), false),
            &tr.get(label_key),
        ) {
            let _ = btn.set_attribute("type", "button");
            let _ = btn.set_attribute("aria-expanded", pressed(mech_expanded));
            let _ = btn.set_attribute("data-bg-mech-toggle", "1");
            let _ = top_el.append_child(&btn);
        }
        if mech_expanded {
            if let Some(chips) = dom_el(doc, "div", "bg-pool-chips") {
                for (key, lbl) in std::iter::once((None, "race.ALL"))
                    .chain(mech_options.iter().map(|&(k, l)| (Some(k), l)))
                {
                    let on = selected == key;
                    if let Some(btn) = dom_text(doc, "button", chip_class(on, false), &tr.get(lbl))
                    {
                        let _ = btn.set_attribute("type", "button");
                        let _ = btn.set_attribute("aria-pressed", pressed(on));
                        let _ = btn.set_attribute("data-bg-mech", key.unwrap_or(""));
                        let _ = chips.append_child(&btn);
                    }
                }
                let _ = top_el.append_child(&chips);
            }
        }
    }

    let _ = panel;
}

#[inline(never)]
#[expect(
    clippy::too_many_arguments,
    reason = "命令式随从池列表区聚合置顶条、置顶分组、等级手风琴与悬停预览"
)]
fn render_pool_rows(
    doc: &Document,
    rows_el: &Element,
    ctx: OverlayCtx,
    pool: &BgPoolVM,
    panel: &BgPanelVM,
    pool_panel: &BgPoolPanelVM,
    filter: &PoolFilter,
    effective: Option<&str>,
    mechanic: Option<&'static str>,
    collapsed: bool,
    peek_tier: Option<i64>,
    open_tiers: &[i64],
) {
    forget_pool_rows(rows_el);
    rows_el.set_text_content(None);
    let tr = ctx.tr;
    if collapsed {
        if let Some(tier) = peek_tier {
            if let Some(g) = pool.tiers.iter().find(|g| g.tier == tier) {
                for m in &g.minions {
                    append_pool_row(doc, rows_el, tr, pool, pool_panel, tier, &m.card_id);
                }
            }
        }
        return;
    }

    pins::append_pin_bar(
        doc,
        rows_el,
        ctx,
        Some(panel),
        &pool_panel.races,
        effective,
        mechanic,
    );

    if !pool_panel.pinned.is_empty() {
        if let Some(head) = dom_el(doc, "div", "sep bg-pool-pinned-head") {
            if let Some(svg) = dom_svg_use(doc, "ic xs", "#i-pin") {
                let _ = head.append_child(&svg);
            }
            let lbl = format!("{} ×{}", tr.get("bg.pin.pinned"), pool_panel.pinned.len());
            if let Some(sp) = dom_text(doc, "span", "sep-label", &lbl) {
                let _ = head.append_child(&sp);
            }
            let _ = rows_el.append_child(&head);
        }
        for p in &pool_panel.pinned {
            append_pool_row(doc, rows_el, tr, pool, pool_panel, p.tier, &p.card_id);
        }
    }

    let tiers = visible_tiers(pool, filter);
    if tiers.is_empty() {
        if let Some(empty) = dom_text(doc, "div", "bg-pool-empty", &tr.get("bg.pool.noMatches")) {
            let _ = empty.set_attribute("role", "status");
            let _ = rows_el.append_child(&empty);
        }
        return;
    }
    for (index, tier, n) in tiers {
        let open = open_tiers.contains(&tier);
        if let Some(ctrl) = dom_el(doc, "div", "bg-pool-tier-controls") {
            let lbl = format!(
                "{} ×{n}",
                tr.fmt("bg.tier", &[("n", tier.to_string().as_str())])
            );
            append_toggle_head(
                doc,
                &ctrl,
                "sep bg-pool-tier tier-head",
                !open,
                &lbl,
                None,
                Some(tier),
            );
            pins::append_shop_pin_button(
                &ctrl,
                ctx,
                Some(panel),
                BgPinKind::Tier,
                &tier.to_string(),
                "bg.tier",
                true,
            );
            let _ = rows_el.append_child(&ctrl);
        }
        if open {
            for id in tier_card_ids(Some(pool), index, filter) {
                append_pool_row(doc, rows_el, tr, pool, pool_panel, tier, &id);
            }
        }
    }
}

/// 本帧同时有 `bgPool` 与宿主池派生数据时才建随从池区块，否则卸下。
#[component]
pub(super) fn PoolHost(st: BgView) -> AnyView {
    let ctx = use_overlay();
    let present = crate::state::memo(move |_| {
        ctx.frame.bg_pool.with(Option::is_some)
            && ctx
                .frame
                .bg_panel
                .with(|p| p.as_ref().is_some_and(|p| p.pool.is_some()))
    });
    let peek_tier = RwSignal::new(None::<i64>);
    let mech_expanded = RwSignal::new(false);
    let top_ref = NodeRef::<leptos::html::Div>::new();
    let rows_ref = NodeRef::<leptos::html::Div>::new();

    on_cleanup(move || {
        if let Some(Some(rows)) = rows_ref.try_get_untracked() {
            forget_pool_rows(rows.as_ref());
        }
    });

    // 过期种族 / 机制自动清零，筛选非空时自动展开命中等级
    crate::state::fx(move |_| {
        if !present.get() {
            return;
        }
        ctx.frame.bg_panel.with(|p| {
            if let Some(pool_panel) = p.as_ref().and_then(|p| p.pool.as_ref()) {
                let stale = st
                    .race
                    .with(|sel| race_is_stale(sel.as_deref(), &pool_panel.races));
                if stale {
                    st.race.set(None);
                }
            }
        });
        let avail_mech = ctx.frame.bg_pool.with(|p| {
            let mut has = [false; BG_POOL_MECHANICS.len()];
            if let Some(pool) = p.as_ref() {
                for tier in &pool.tiers {
                    for card in &tier.minions {
                        for tag in &card.mechanics {
                            if let Some(i) = BG_POOL_MECHANICS.iter().position(|(k, _)| k == tag) {
                                has[i] = true;
                            }
                        }
                    }
                }
            }
            has
        });
        if let Some(sel) = st.pool_mechanic.get() {
            let ok = BG_POOL_MECHANICS
                .iter()
                .position(|(k, _)| *k == sel)
                .is_some_and(|i| avail_mech[i]);
            if !ok {
                st.pool_mechanic.set(None);
            }
        }
    });

    crate::state::fx(move |_| {
        if !present.get() {
            return;
        }
        let mech = st.pool_mechanic.get();
        let query = st.pool_query.with(|q| lower_case(q.trim()));
        if mech.is_none() && query.is_empty() {
            return;
        }
        let race = ctx.frame.bg_panel.with(|p| {
            let races = p
                .as_ref()
                .and_then(|p| p.pool.as_ref())
                .map(|p| p.races.as_slice())
                .unwrap_or(&[]);
            st.race
                .with(|sel| bg_pool_effective_race(sel.as_deref(), races).map(str::to_owned))
        });
        let filter = PoolFilter {
            race,
            mechanic: mech,
            query,
        };
        let tiers = ctx.frame.bg_pool.with(|p| {
            p.as_ref()
                .map(|p| visible_tiers(p, &filter))
                .unwrap_or_default()
        });
        let next: Vec<i64> = tiers.into_iter().map(|(_, t, _)| t).collect();
        if st.open_tiers.with_untracked(|cur| *cur != next) {
            st.open_tiers.set(next);
        }
    });

    // 顶栏（头 / 快捷本 / 种族 / 机制）独立渲染，不干扰搜索框焦点
    crate::state::fx(move |_| {
        let _dict = ctx.tr.tracked();
        let Some(top_el) = top_ref.get() else { return };
        let top_el: &Element = top_el.as_ref();
        if !present.get() {
            top_el.set_text_content(None);
            return;
        }
        let Some(doc) = top_el.owner_document() else {
            return;
        };
        let collapsed = st.pool_collapsed.get();
        let peek = peek_tier.get();
        let open_tiers = st.open_tiers.get();
        let expanded = mech_expanded.get();
        let _mech = st.pool_mechanic.get();
        let _race = st.race.get();
        ctx.frame.bg_pool.with(|p| {
            ctx.frame.bg_panel.with(|panel| {
                let (Some(pool), Some(panel)) = (p.as_ref(), panel.as_ref()) else {
                    return;
                };
                let Some(pool_panel) = panel.pool.as_ref() else {
                    return;
                };
                let effective = st.race.with_untracked(|sel| {
                    bg_pool_effective_race(sel.as_deref(), &pool_panel.races).map(str::to_owned)
                });
                let mech_options: Vec<_> = BG_POOL_MECHANICS
                    .iter()
                    .copied()
                    .filter(|(key, _)| {
                        pool.tiers.iter().any(|t| {
                            t.minions
                                .iter()
                                .any(|m| m.mechanics.iter().any(|tag| tag == key))
                        })
                    })
                    .collect();
                render_pool_top(
                    &doc,
                    top_el,
                    ctx,
                    st,
                    pool,
                    panel,
                    pool_panel,
                    effective.as_deref(),
                    &mech_options,
                    expanded,
                    collapsed,
                    peek,
                    &open_tiers,
                );
            });
        });
    });

    // 列表区（置顶条 / 已置顶 / 等级手风琴 / 行）独立渲染
    crate::state::fx(move |_| {
        let _dict = ctx.tr.tracked();
        let Some(rows_el) = rows_ref.get() else {
            return;
        };
        let rows_el: &Element = rows_el.as_ref();
        if !present.get() {
            forget_pool_rows(rows_el);
            rows_el.set_text_content(None);
            return;
        }
        let Some(doc) = rows_el.owner_document() else {
            return;
        };
        let collapsed = st.pool_collapsed.get();
        let peek = peek_tier.get();
        let open_tiers = st.open_tiers.get();
        let mech = st.pool_mechanic.get();
        let query = st.pool_query.with(|q| lower_case(q.trim()));
        let _race = st.race.get();
        ctx.frame.bg_pool.with(|p| {
            ctx.frame.bg_panel.with(|panel| {
                let (Some(pool), Some(panel)) = (p.as_ref(), panel.as_ref()) else {
                    return;
                };
                let Some(pool_panel) = panel.pool.as_ref() else {
                    return;
                };
                let effective = st.race.with_untracked(|sel| {
                    bg_pool_effective_race(sel.as_deref(), &pool_panel.races).map(str::to_owned)
                });
                let filter = PoolFilter {
                    race: effective.clone(),
                    mechanic: mech,
                    query: query.clone(),
                };
                render_pool_rows(
                    &doc,
                    rows_el,
                    ctx,
                    pool,
                    panel,
                    pool_panel,
                    &filter,
                    effective.as_deref(),
                    mech,
                    collapsed,
                    peek,
                    &open_tiers,
                );
            });
        });
    });

    let on_over = move |ev: web_sys::MouseEvent| {
        if !st.pool_collapsed.get_untracked() {
            return;
        }
        let tier = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest("[data-bg-tier]").ok().flatten())
            .and_then(|btn| btn.get_attribute("data-bg-tier"))
            .and_then(|s| s.parse::<i64>().ok());
        if let Some(t) = tier {
            if peek_tier.get_untracked() != Some(t) {
                peek_tier.set(Some(t));
            }
        }
    };

    let on_leave = move |_: web_sys::MouseEvent| {
        let in_pool = crate::bridge::document()
            .and_then(|d| d.query_selector("#hm-pool-tooltip:hover").ok().flatten())
            .is_some();
        if !in_pool && peek_tier.get_untracked().is_some() {
            peek_tier.set(None);
        }
    };

    let on_click = move |ev: web_sys::MouseEvent| {
        if pins::handle_pin_click(&ev) {
            return;
        }
        let Some(target) = ev.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
            return;
        };
        if target.closest(".bg-pool-head").ok().flatten().is_some() {
            ev.stop_propagation();
            peek_tier.set(None);
            st.pool_collapsed.update(|c| *c = !*c);
            return;
        }
        if let Some(btn) = target.closest("[data-bg-tier]").ok().flatten() {
            if let Some(t) = btn
                .get_attribute("data-bg-tier")
                .and_then(|s| s.parse::<i64>().ok())
            {
                ev.stop_propagation();
                peek_tier.set(None);
                let sole_open = !st.pool_collapsed.get_untracked()
                    && st.open_tiers.with_untracked(|v| v.as_slice() == [t]);
                if sole_open {
                    st.open_tiers.set(Vec::new());
                    st.pool_collapsed.set(true);
                } else {
                    st.pool_collapsed.set(false);
                    st.open_tiers.set(vec![t]);
                }
            }
            return;
        }
        if let Some(btn) = target.closest("[data-bg-race]").ok().flatten() {
            if let Some(race) = btn.get_attribute("data-bg-race") {
                ev.stop_propagation();
                st.race.set(Some(race));
            }
            return;
        }
        if target
            .closest("[data-bg-mech-toggle]")
            .ok()
            .flatten()
            .is_some()
        {
            ev.stop_propagation();
            mech_expanded.update(|open| *open = !*open);
            return;
        }
        if let Some(btn) = target.closest("[data-bg-mech]").ok().flatten() {
            ev.stop_propagation();
            let raw = btn.get_attribute("data-bg-mech").unwrap_or_default();
            let chosen = BG_POOL_MECHANICS
                .iter()
                .find(|(k, _)| *k == raw)
                .map(|(k, _)| *k);
            st.pool_mechanic.set(chosen);
            mech_expanded.set(false);
            return;
        }
        if let Some(hd) = target.closest("[data-tier-toggle]").ok().flatten() {
            if let Some(t) = hd
                .get_attribute("data-tier-toggle")
                .and_then(|s| s.parse::<i64>().ok())
            {
                ev.stop_propagation();
                st.open_tiers
                    .update(|list| match list.iter().position(|x| *x == t) {
                        Some(i) => {
                            list.remove(i);
                        }
                        None => list.push(t),
                    });
            }
        }
    };

    let on_keydown = move |ev: web_sys::KeyboardEvent| {
        if let Some(el) = ev
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|el| el.closest("[role='button']").ok().flatten())
        {
            if ev.key() == "Enter" || ev.key() == " " {
                ev.prevent_default();
                if let Ok(he) = el.dyn_into::<HtmlElement>() {
                    he.click();
                }
            }
        } else {
            key_activate(ev);
        }
    };

    let show_search = move || {
        present.get()
            && !st.pool_collapsed.get()
            && (ctx.solo == Some(PanelName::Bg) || !ctx.frame.locked.get())
    };

    view! {
        <div
            class="bg-pool-block"
            hidden=move || !present.get()
            on:click=on_click
            on:contextmenu=pins::pool_context_pin
            on:mouseover=on_over
            on:mouseleave=on_leave
            on:keydown=on_keydown
        >
            <div style="display:contents" node_ref=top_ref></div>
            <input
                class="bg-pool-search"
                type="search"
                hidden=move || !show_search()
                placeholder=ctx.tr.t("bg.pool.search")
                aria-label=ctx.tr.t("bg.pool.search")
                prop:value=move || st.pool_query.get()
                on:input=move |event| st.pool_query.set(event_target_value(&event))
            />
            <div style="display:contents" node_ref=rows_ref></div>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::types::{BgPoolMinionVM, BgPoolTierVM, UiText};

    fn minion(id: &str, races: &[&str], remaining: Option<i64>) -> BgPoolMinionVM {
        BgPoolMinionVM {
            card_id: id.to_owned(),
            name: format!("名{id}"),
            races: races.iter().map(|r| (*r).to_owned()).collect(),
            mechanics: Vec::new(),
            seen: None,
            remaining,
        }
    }

    fn pool() -> BgPoolVM {
        BgPoolVM {
            tiers: vec![
                BgPoolTierVM {
                    tier: 1,
                    minions: vec![
                        minion("BG_MURLOC", &["MURLOC"], Some(15)),
                        minion("BG_MECH", &["MECHANICAL"], Some(15)),
                    ],
                },
                BgPoolTierVM {
                    tier: 3,
                    minions: vec![minion("BG_BEAST", &["BEAST"], None)],
                },
            ],
        }
    }

    fn chip(race: &str) -> BgRaceChipVM {
        BgRaceChipVM {
            race: race.to_owned(),
            text: UiText::raw(race),
            pinned: false,
        }
    }

    #[test]
    fn stale_race_falls_back() {
        let races = [chip("BEAST"), chip("DEMON")];
        assert!(race_is_stale(Some("MURLOC"), &races));
        assert!(!race_is_stale(Some("BEAST"), &races));
        assert!(!race_is_stale(Some("ALL"), &races));
        assert!(!race_is_stale(None, &races));
        assert!(!race_is_stale(Some(""), &races));
    }

    #[test]
    fn tiers_follow_the_race_filter() {
        let p = pool();
        let all = PoolFilter::default();
        let for_race = |race: &str| PoolFilter {
            race: Some(race.to_owned()),
            ..PoolFilter::default()
        };
        assert_eq!(visible_tiers(&p, &all), vec![(0, 1, 2), (1, 3, 1)]);
        assert_eq!(visible_tiers(&p, &for_race("BEAST")), vec![(1, 3, 1)]);
        assert_eq!(
            visible_tiers(&p, &for_race("MECH")),
            Vec::<(usize, i64, usize)>::new(),
            "按原名比对，不做部落归一"
        );
        assert_eq!(tier_card_ids(Some(&p), 0, &all), ["BG_MURLOC", "BG_MECH"]);
        assert_eq!(
            tier_card_ids(Some(&p), 0, &for_race("MURLOC")),
            ["BG_MURLOC"]
        );
        assert!(tier_card_ids(Some(&p), 9, &all).is_empty());
        assert!(tier_card_ids(None, 0, &all).is_empty());
    }

    #[test]
    fn row_flags_and_left_text() {
        let vm = BgPoolPanelVM {
            pinned_rows: vec!["BG_MURLOC".to_owned(), "BG_MECH".to_owned()],
            pinned_minions: vec!["BG_MECH".to_owned()],
            ..BgPoolPanelVM::default()
        };
        assert_eq!(pin_flags(Some(&vm), "BG_MECH"), (true, true));
        assert_eq!(
            pin_flags(Some(&vm), "BG_MURLOC"),
            (true, false),
            "种族置顶命中：行描边、图钉不按下"
        );
        assert_eq!(pin_flags(Some(&vm), "BG_X"), (false, false));
        assert_eq!(pin_flags(None, "BG_MECH"), (false, false));
        assert_eq!(row_class(true), "row pinned");
        assert_eq!(pin_class(true), "bg-pin on");
        assert_eq!(chip_class(true, true), "bg-pool-chip active pinned");
        assert_eq!(chip_class(false, false), "bg-pool-chip");
        let p = pool();
        let m = find_minion(Some(&p), 1, "BG_MECH").expect("一本档里有机械");
        assert_eq!(m.remaining, Some(15));
        assert_eq!(
            find_minion(Some(&p), 1, "BG_BEAST").map(|m| m.name),
            Some("名BG_BEAST".to_owned()),
            "等级对不上时全池找"
        );
        assert_eq!(find_minion(Some(&p), 1, "BG_NONE"), None);
    }

    #[test]
    fn pool_left_formats_copies_seen_and_remaining() {
        let with =
            |template: &str| crate::test_support::tr_with(&[("overlay.bgPoolLeft", template)]);
        let known = PoolMinion {
            name: String::new(),
            remaining: Some(12),
            seen: Some(3),
        };
        let tr = with("共 {k} · 我方 {seen}");
        assert_eq!(pool_left(tr, &known), "共 15 · 我方 3");
        let unseen = PoolMinion {
            seen: None,
            ..known.clone()
        };
        assert_eq!(pool_left(tr, &unseen), "共 12 · 我方 0");
        assert_eq!(pool_left(with("余 {n}（{seen}）"), &known), "余 12（3）");
        let unknown = PoolMinion {
            remaining: None,
            ..known
        };
        assert_eq!(pool_left(tr, &unknown), "");
    }
}
