//! 池浮层的统一异步详情与手牌状态解析（点击钉住与悬停共用同一条解析管线）。

use std::rc::Rc;

use hm_contract::types::{CardDetailVM, CardQueryContext, MatchSide, UiText};
use leptos::prelude::*;
use web_sys::Element;

use super::dom::render_pool_dom;
use super::groups::{build_preview_groups, current, detail_intel_rows, groups, match_started};
use super::{
    anchor_for_row, close_hover, close_played, current_ctx, lookup_row_premium, owner_panel_of,
    row_gem_cost, source_stage_of, with_state, with_state_ref, CardPreview, DrillEntry, Group,
    MainCard, PlayedContent, PlayedPanel, Query, RowHover, EXCAVATE, QUERY, ROW_HOVER,
};
use crate::components::card_details::{fetch_counter_preview, fetch_details, peek_cached_details};
use crate::overlay::synergy::{attrs, OverlayCtx};

pub(super) const PLAYED_ROW: &str =
    ":is(#deck-panel, #opp-panel, #secret-cands, #arena-draft-panel, #arena-draft-stage, #bg-panel, #mulligan-stage, #discover-stage) [data-card-id], [data-opp-hand='1'][data-entity-id]";

const NON_PIN_CHILD: &str =
    "button, .sep, .sideboard-trigger, .secret-excl-btn, .bg-pin-btn, .bg-hero-row";

pub(in crate::overlay) fn is_pinnable_target(target: &Element) -> bool {
    if target.closest("#hm-pool-tooltip").ok().flatten().is_some()
        || target.closest(NON_PIN_CHILD).ok().flatten().is_some()
    {
        return false;
    }
    target.closest(PLAYED_ROW).ok().flatten().is_some()
}

pub(in crate::overlay) fn click_played_key(target: &Element) -> bool {
    if !is_pinnable_target(target) {
        return false;
    }
    click_played(target)
}

/// 键盘 Enter / Space 激活浮层内的卡牌面、拼装选项、排序按钮或展开全部按钮。
pub(in crate::overlay) fn activate_pool_card_key(target: &Element) -> bool {
    if target.closest("#hm-pool-tooltip").ok().flatten().is_none() {
        return false;
    }
    let Some(ctx) = current_ctx() else {
        return false;
    };
    handle_inside_pool_click(ctx, target)
}

/// 弹出 `#hm-pool-tooltip` 的上一级嵌套钻取（Esc 或返回按钮调用）；栈空时返回 `false`。
pub(in crate::overlay) fn pop_pool_drill() -> bool {
    with_state(|s| {
        let entry = s.drill_stack.pop()?;
        let panel = s.played.as_mut()?;
        s.played_request = s.played_request.wrapping_add(1);
        panel.request = s.played_request;
        panel.card_id = entry.card_id;
        panel.name = entry.name;
        panel.side = entry.side;
        panel.entity_id = entry.entity_id;
        panel.is_opp_hand = entry.is_opp_hand;
        panel.opponent_row = entry.opponent_row;
        panel.premium = entry.premium;
        panel.fetched_revision = entry.fetched_revision;
        panel.main_card = entry.main_card;
        panel.fetching = false;
        s.played_content = entry.content;
        s.rendered_id = None;
        render_pool_dom(s);
        Some(true)
    })
    .flatten()
    .unwrap_or(false)
}

fn handle_inside_pool_click(ctx: OverlayCtx, target: &Element) -> bool {
    if target.closest(".hm-pool-close").ok().flatten().is_some() {
        return false;
    }
    if let Some(sort_btn) = target.closest("[data-assemble-sort]").ok().flatten() {
        if let Some(val) = sort_btn.get_attribute("data-assemble-sort") {
            let parsed = if val == "pickRate" {
                hm_contract::types::AssemblePoolSort::PickRate
            } else {
                hm_contract::types::AssemblePoolSort::Appearance
            };
            crate::overlay::tools::set_setting_one(
                "assemblePoolSort",
                serde_json::Value::String(val),
            );
            let _ = with_state(|s| {
                s.assemble_sort_override = Some(parsed);
                render_pool_dom(s);
            });
        }
        return true;
    }
    if let Some(exp_btn) = target.closest("[data-pool-expand-group]").ok().flatten() {
        if let Some(idx) = exp_btn
            .get_attribute("data-pool-expand-group")
            .and_then(|v| v.parse::<usize>().ok())
        {
            let _ = with_state(|s| {
                if !s.expanded_groups.contains(&idx) {
                    s.expanded_groups.push(idx);
                }
                render_pool_dom(s);
            });
        }
        return true;
    }
    if target
        .closest("[data-pool-back='1']")
        .ok()
        .flatten()
        .is_some()
    {
        return pop_pool_drill();
    }
    if let Some(crumb) = target.closest("[data-pool-crumb]").ok().flatten() {
        if let Some(idx) = crumb
            .get_attribute("data-pool-crumb")
            .and_then(|v| v.parse::<usize>().ok())
        {
            let popped = with_state(|s| {
                if idx >= s.drill_stack.len() {
                    return false;
                }
                let entry = s.drill_stack.swap_remove(idx);
                s.drill_stack.truncate(idx);
                let Some(panel) = s.played.as_mut() else {
                    return false;
                };
                s.played_request = s.played_request.wrapping_add(1);
                panel.request = s.played_request;
                panel.card_id = entry.card_id;
                panel.name = entry.name;
                panel.side = entry.side;
                panel.entity_id = entry.entity_id;
                panel.is_opp_hand = entry.is_opp_hand;
                panel.opponent_row = entry.opponent_row;
                panel.premium = entry.premium;
                panel.fetched_revision = entry.fetched_revision;
                panel.main_card = entry.main_card;
                panel.fetching = false;
                s.played_content = entry.content;
                s.rendered_id = None;
                render_pool_dom(s);
                true
            })
            .unwrap_or(false);
            if popped {
                return true;
            }
        }
    }
    let Some(face) = target
        .closest(".hm-pool-grid .hm-pool-face[data-pool-card], .hm-assemble-opt[data-pool-card]")
        .ok()
        .flatten()
    else {
        return true;
    };
    let Some(child_id) = face
        .get_attribute("data-pool-card")
        .filter(|s| !s.is_empty())
    else {
        return true;
    };
    let child_name = face.get_attribute("data-pool-name").unwrap_or_default();
    let child_cost: Option<i64> = face
        .get_attribute("data-pool-cost")
        .and_then(|v| v.parse().ok());
    let started = match_started(ctx);
    let (drilled, cleanup) = with_state(|s| {
        let mut promoted = false;
        let mut was_mem = false;
        let mut took_ui_hover = false;
        if s.played.is_none() {
            let Some(anchor) = s.opp_anchor.clone().or_else(|| s.native_anchor.clone()) else {
                return (false, HoverCleanup::None);
            };
            let Some(dummy_row) = s.hover_el.clone() else {
                return (false, HoverCleanup::None);
            };
            promoted = true;
            was_mem = std::mem::replace(&mut s.mem_opp_hand_active, false);
            let root_main = s.opp_main.clone();
            let root_cid = root_main
                .as_ref()
                .map(|m| m.card_id.clone())
                .unwrap_or_default();
            let root_name = root_main
                .as_ref()
                .map(|m| m.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| ctx.tr.now().text("pop.related"));
            let (groups, intel) = if s.has_opp_content() {
                (s.opp.clone(), s.opp_intel.clone())
            } else {
                (s.hover.clone(), s.hover_intel.clone())
            };
            let (
                root_cid,
                root_side,
                root_entity_id,
                root_is_opp_hand,
                root_opponent_row,
                root_premium,
            ) = if let Some((q, _)) = QUERY.with_borrow_mut(Option::take) {
                took_ui_hover = !was_mem;
                (
                    q.card_id,
                    q.side,
                    Some(q.entity),
                    q.side == MatchSide::Opp,
                    false,
                    0,
                )
            } else if let Some(rh) = ROW_HOVER.with_borrow_mut(Option::take) {
                took_ui_hover = !was_mem;
                (
                    root_cid,
                    rh.context.as_ref().map_or(MatchSide::Me, |c| c.side),
                    rh.context.as_ref().and_then(|c| c.entity_id),
                    false,
                    rh.opponent_row,
                    rh.premium.and_then(|p| u8::try_from(p).ok()).unwrap_or(0),
                )
            } else if let Some((_, q)) = EXCAVATE.with_borrow_mut(Option::take) {
                (root_cid, q.side, None, false, false, 0)
            } else {
                (root_cid, s.hover_side, None, false, false, 0)
            };
            s.fixed_excavate = None;
            s.played_request = s.played_request.wrapping_add(1);
            let req = s.played_request;
            s.played_anchor = Some(anchor);
            s.played_content = PlayedContent::Ready { groups, intel };
            s.played = Some(PlayedPanel {
                request: req,
                card_id: root_cid,
                row: s.hover_source_el.clone().unwrap_or(dummy_row),
                pinned_from_hover: true,
                owner_panel: s.hover_owner_panel,
                source_stage: s.hover_stage_id,
                side: root_side,
                entity_id: root_entity_id,
                is_opp_hand: root_is_opp_hand,
                opponent_row: root_opponent_row,
                started,
                name: root_name,
                premium: root_premium,
                main_card: root_main,
                fetched_revision: s.opp_revision,
                fetching: false,
            });
            s.opp.clear();
            s.opp_intel.clear();
            s.opp_main = None;
            s.hover.clear();
            s.hover_intel.clear();
        }
        let cleanup = drill_promotion_cleanup(was_mem, took_ui_hover);
        let lite = s.find_pool_lite(&child_id);
        let Some(panel) = s.played.as_mut() else {
            return (false, cleanup);
        };
        if panel.card_id == child_id {
            if promoted {
                render_pool_dom(s);
            }
            return (false, cleanup);
        }
        let cur_cost = panel.main_card.as_ref().and_then(|m| m.cost);
        let entry = DrillEntry {
            card_id: panel.card_id.clone(),
            name: panel.name.clone(),
            cost: cur_cost,
            side: panel.side,
            entity_id: panel.entity_id,
            is_opp_hand: panel.is_opp_hand,
            opponent_row: panel.opponent_row,
            premium: panel.premium,
            fetched_revision: panel.fetched_revision,
            main_card: panel.main_card.clone(),
            content: s.played_content.clone(),
        };
        s.drill_stack.push(entry);
        let resolved_name = if !child_name.is_empty() {
            child_name.clone()
        } else {
            lite.as_ref()
                .map(|l| l.name.clone())
                .unwrap_or_else(|| child_id.clone())
        };
        let next_main = match lite {
            Some(ref l) => MainCard::from_lite(l, child_cost, None, &child_id),
            None => MainCard::plain(child_id.clone(), resolved_name.clone(), child_cost),
        };
        s.played_request = s.played_request.wrapping_add(1);
        panel.request = s.played_request;
        panel.card_id = child_id;
        panel.name = resolved_name;
        panel.main_card = Some(next_main);
        panel.is_opp_hand = false;
        panel.opponent_row = false;
        panel.entity_id = None;
        panel.premium = 0;
        panel.fetched_revision = None;
        panel.fetching = false;
        s.played_content = PlayedContent::Loading;
        s.rendered_id = None;
        render_pool_dom(s);
        (true, cleanup)
    })
    .unwrap_or((false, HoverCleanup::None));
    // 严格在释放 STATE 借用后再撤销协同高亮（含 panel.card_id == child_id 早退分支，防 ui_hover 永驻卡死 repaint）。
    apply_hover_cleanup(ctx, cleanup);
    if drilled {
        refresh_played();
    }
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HoverCleanup {
    None,
    ClearMemOpp,
    ClearUi,
}

fn drill_promotion_cleanup(was_mem: bool, took_ui_hover: bool) -> HoverCleanup {
    if was_mem {
        HoverCleanup::ClearMemOpp
    } else if took_ui_hover {
        HoverCleanup::ClearUi
    } else {
        HoverCleanup::None
    }
}

fn opp_switch_cleanup(changed: bool, same_target: bool, mem_opp_hand_active: bool) -> HoverCleanup {
    if !changed || same_target {
        HoverCleanup::None
    } else if mem_opp_hand_active {
        HoverCleanup::ClearMemOpp
    } else {
        HoverCleanup::ClearUi
    }
}

fn apply_hover_cleanup(ctx: OverlayCtx, cleanup: HoverCleanup) {
    match cleanup {
        HoverCleanup::None => {}
        HoverCleanup::ClearMemOpp => crate::overlay::synergy::clear_mem_opp_hover(),
        HoverCleanup::ClearUi => crate::overlay::synergy::apply_ui_hover(ctx, None),
    }
}

/// 点击记牌器卡牌行、手牌胶囊或选秀/留牌格可钉住双栏浮层；点击池内子卡支持多级嵌套钻取。
pub(in crate::overlay) fn click_played(target: &Element) -> bool {
    let Some(ctx) = current_ctx() else {
        return false;
    };
    if target
        .closest("#hm-pool-tooltip .hm-pool-main, #hm-pool-tooltip .hm-pool-side-col")
        .ok()
        .flatten()
        .is_some()
    {
        return handle_inside_pool_click(ctx, target);
    }
    if target.closest(NON_PIN_CHILD).ok().flatten().is_some() {
        return false;
    }
    close_hover();
    let Some(row) = target.closest(PLAYED_ROW).ok().flatten() else {
        close_played();
        return false;
    };
    let is_opp_hand = row.has_attribute(attrs::OPP_HAND);
    let entity_id: Option<i64> = row
        .get_attribute(attrs::ENTITY_ID)
        .and_then(|v| v.parse().ok());
    let card_id = row.get_attribute(attrs::CARD_ID).unwrap_or_default();
    if card_id.is_empty() && !(is_opp_hand && entity_id.is_some()) {
        return false;
    }
    let same_row =
        with_state_ref(|s| s.played.as_ref().is_some_and(|p| p.row == row)).unwrap_or(false);
    if same_row {
        close_played();
        return true;
    }
    let side = row
        .closest(attrs::CARD_SIDE_SEL)
        .ok()
        .flatten()
        .and_then(|el| el.get_attribute(attrs::CARD_SIDE))
        .map_or(
            if is_opp_hand {
                MatchSide::Opp
            } else {
                MatchSide::Me
            },
            |s| {
                if s == "opp" {
                    MatchSide::Opp
                } else {
                    MatchSide::Me
                }
            },
        );
    let opponent_row =
        row.has_attribute("data-opp-played") || row.has_attribute("data-opp-summoned");
    let raw_prem = lookup_row_premium(ctx, Some(side), &card_id, &row);
    let premium = u8::try_from(raw_prem.unwrap_or(0)).unwrap_or(0);
    let name = ctx
        .frame
        .opp
        .with_untracked(|opp| {
            let opp = opp.as_ref()?;
            if row.has_attribute("data-opp-summoned") {
                return opp
                    .summoned
                    .iter()
                    .find(|c| c.card_id == card_id)
                    .map(|c| c.name.clone());
            }
            if row.has_attribute("data-opp-played") {
                return opp
                    .played
                    .iter()
                    .find(|c| c.card_id == card_id)
                    .map(|c| c.name.clone());
            }
            None
        })
        .or_else(|| {
            row.get_attribute("data-card-name")
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| {
            row.query_selector(".name, .bg-offer-name, .bg-env-label")
                .ok()
                .flatten()
                .and_then(|n| n.text_content())
                .map(|s| s.trim().to_owned())
                .unwrap_or_default()
        });
    let started = match_started(ctx);
    let Some(anchor) = anchor_for_row(&row, true) else {
        return false;
    };
    let owner_panel = owner_panel_of(&row);
    let source_stage = source_stage_of(&row);
    let initial_main = (!card_id.is_empty() && !is_opp_hand).then(|| MainCard {
        card_id: card_id.clone(),
        name: name.clone(),
        cost: row_gem_cost(&row),
        premium: raw_prem,
        lite: None,
        assemble: None,
    });
    close_played();
    let _ = with_state(|s| {
        s.played_request = s.played_request.wrapping_add(1);
        let request = s.played_request;
        s.played_anchor = Some(anchor);
        let _ = row.set_attribute("data-pool-pinned", "1");
        if row.has_attribute("aria-expanded") {
            let _ = row.set_attribute("aria-expanded", "true");
        }
        s.played_content = PlayedContent::Loading;
        s.played = Some(PlayedPanel {
            request,
            card_id,
            row,
            pinned_from_hover: false,
            owner_panel,
            source_stage,
            side,
            entity_id,
            is_opp_hand,
            opponent_row,
            started,
            name,
            premium,
            main_card: initial_main,
            fetched_revision: None,
            fetching: false,
        });
        render_pool_dom(s);
    });
    refresh_played();
    true
}

pub(super) fn pool_revision(ctx: OverlayCtx) -> (Option<u64>, u64) {
    ctx.state.with_untracked(|state| {
        state.as_ref().map_or((None, 0), |state| {
            (
                state.overlay.as_ref().and_then(|vm| vm.power_revision),
                state.cards_db.revision,
            )
        })
    })
}

fn resolve_live_hand_main(
    detail: Option<&CardDetailVM>,
    preview: &CardPreview,
    main_card: Option<MainCard>,
    fetch_cid: &str,
    query_cid: &str,
) -> Option<MainCard> {
    detail
        .and_then(|d| {
            d.card
                .as_ref()
                .filter(|_| preview.known_main || preview.drawer_static_only)
                .map(|c| {
                    let fallback_id = if preview.drawer_static_only {
                        fetch_cid
                    } else {
                        query_cid
                    };
                    MainCard::from_lite(
                        c,
                        main_card.as_ref().and_then(|m| m.cost),
                        None,
                        fallback_id,
                    )
                    .with_assemble(d.assemble.clone())
                })
        })
        .or_else(|| {
            let asm = detail.and_then(|d| d.assemble.clone());
            main_card.map(|m| m.with_assemble(asm))
        })
}

fn append_live_hand_detail(
    ctx: OverlayCtx,
    preview: &CardPreview,
    detail: Option<&CardDetailVM>,
    panels: &mut Vec<Group>,
    intel: &mut Vec<(String, String)>,
) -> bool {
    if preview.drawer_static_only {
        if let Some(detail) = detail {
            for row in detail_intel_rows(ctx, detail) {
                if !intel.contains(&row) {
                    intel.push(row);
                }
            }
            // 无独立候选池时一并展示抽牌源卡 X 的关联卡面；已有候选池时完整保留候选池。
            let has_own_pool = preview.cards.as_ref().is_some_and(|c| !c.is_empty())
                || !preview.selected_gifts.is_empty()
                || !preview.unchosen.is_empty();
            if !has_own_pool {
                panels.extend(groups(ctx, detail));
            }
        }
        return false;
    }
    let mut fixed_loaded = false;
    if let Some(detail) = detail.filter(|d| d.query_side == Some(MatchSide::Opp)) {
        for row in detail_intel_rows(ctx, detail) {
            if !intel.contains(&row) {
                intel.push(row);
            }
        }
        let empty_transform = preview.live
            && preview.transform_cost.is_some()
            && preview.cost_transform
            && detail.dynamic.is_none();
        fixed_loaded = preview.fixed_shift.is_some()
            && (empty_transform
                || detail.dynamic.as_ref().is_some_and(|pool| {
                    preview.mirror_roll.is_some()
                        || (matches!(
                            pool.title_key.as_deref(),
                            Some(
                                "pop.shiftingHandForms"
                                    | "pop.currentHandPoisonous"
                                    | "pop.currentHandSpellDamage"
                                    | "pop.currentHandStealth"
                                    | "pop.alarashiHandForms"
                                    | "pop.transformedHandForms"
                            )
                        ) && !pool.cards.is_empty())
                }));
        panels.extend(groups(ctx, detail));
        if empty_transform {
            panels.push(Group {
                label: ctx.tr.now().text("pop.noHandTransformResults"),
                ..Group::default()
            });
        }
    }
    fixed_loaded
}

pub(super) fn refresh_played() {
    let Some(ctx) = current_ctx() else { return };
    let revision = pool_revision(ctx);
    let query = with_state(|s| {
        let panel = s.played.as_mut()?;
        if panel.fetching || !played_needs_refresh(panel.fetched_revision, revision) {
            return None;
        }
        panel.fetching = true;
        let live_cost = if s.drill_stack.is_empty() && !panel.pinned_from_hover {
            row_gem_cost(&panel.row)
        } else {
            None
        };
        Some((
            panel.request,
            panel.card_id.clone(),
            panel.premium,
            panel.side,
            panel.entity_id,
            panel.is_opp_hand,
            panel.opponent_row,
            panel.started,
            live_cost,
        ))
    })
    .flatten();
    let Some((
        request,
        card_id,
        premium,
        side,
        entity_id,
        is_opp_hand,
        opponent_row,
        started,
        live_cost,
    )) = query
    else {
        return;
    };
    if is_opp_hand {
        let Some((eid, st)) = entity_id.zip(started) else {
            close_played();
            return;
        };
        let q = Query {
            side,
            entity: eid,
            card_id: card_id.clone(),
            started: st,
        };
        let Some(preview) = current(ctx, &q).map(Rc::new) else {
            close_played();
            return;
        };
        let panels = build_preview_groups(ctx, side, &preview);
        let intel = preview.intel.clone();
        let main_card = preview.main_card.clone();
        let needs_live = preview.live
            && preview.cards.as_ref().is_none_or(Vec::is_empty)
            && (!q.card_id.is_empty() || preview.anchor_card_id.is_some());
        let needs_drawer =
            preview.drawer_static_only && main_card.as_ref().is_some_and(|m| !m.card_id.is_empty());
        if !needs_live && !needs_drawer {
            let _ = with_state(|s| {
                if let Some(panel) = s.played.as_mut().filter(|p| p.request == request) {
                    panel.fetching = false;
                    panel.fetched_revision = Some(revision);
                    panel.main_card = main_card;
                    s.played_content = PlayedContent::Ready {
                        groups: panels,
                        intel,
                    };
                    render_pool_dom(s);
                }
            });
            return;
        }
        let fetch_cid = if needs_drawer {
            main_card
                .as_ref()
                .map(|m| m.card_id.clone())
                .unwrap_or_default()
        } else if q.card_id.is_empty() {
            preview.anchor_card_id.clone().unwrap_or_default()
        } else {
            q.card_id.clone()
        };
        let _ = with_state(|s| {
            if let Some(panel) = s.played.as_mut().filter(|p| p.request == request) {
                panel.main_card.clone_from(&main_card);
                s.played_content = PlayedContent::Ready {
                    groups: panels.clone(),
                    intel: intel.clone(),
                };
                render_pool_dom(s);
            }
        });
        spawn_pool_job(
            ctx,
            revision,
            AsyncPoolJob::LiveHand(Box::new(LiveHandJob {
                pinned: true,
                request,
                query: q,
                fetch_cid,
                preview,
                panels,
                intel,
                main_card,
            })),
        );
        return;
    }

    // 未钉住计数器（如 EXCAVATE）或原生悬停钻取提升后根 `card_id` 为空，退回时不发起空卡号详情请求以免把根池覆写为 Unavailable。
    if card_id.is_empty() {
        let _ = with_state(|s| {
            if let Some(panel) = s.played.as_mut().filter(|p| p.request == request) {
                panel.fetching = false;
                panel.fetched_revision = Some(revision);
            }
        });
        return;
    }

    spawn_pool_job(
        ctx,
        revision,
        AsyncPoolJob::PinnedRow {
            request,
            card_id,
            premium,
            side,
            entity_id,
            opponent_row,
            started,
            live_cost,
        },
    );
}

fn played_needs_refresh(previous: Option<(Option<u64>, u64)>, current: (Option<u64>, u64)) -> bool {
    previous.is_none_or(|(power, cards)| {
        cards != current.1 || (current.0.is_some() && power != current.0)
    })
}

pub(super) fn counter_selector(
    side: MatchSide,
    counter_id: hm_contract::counters::SpecialCounterId,
) -> String {
    let side_attr = match side {
        MatchSide::Me => "mine",
        MatchSide::Opp => "opp",
    };
    format!(
        "[data-counter='{}'][data-counter-side='{side_attr}']",
        counter_id.as_str()
    )
}

struct LiveHandJob {
    pinned: bool,
    request: u64,
    query: Query,
    fetch_cid: String,
    preview: Rc<CardPreview>,
    panels: Vec<Group>,
    intel: Vec<(String, String)>,
    main_card: Option<MainCard>,
}

enum AsyncPoolJob {
    Counter {
        request: u64,
        counter_id: hm_contract::counters::SpecialCounterId,
        query: CardQueryContext,
        badge_version: Option<Box<(UiText, u64)>>,
    },
    HoverRow {
        request: u64,
        target: RowHover,
    },
    LiveHand(Box<LiveHandJob>),
    PinnedRow {
        request: u64,
        card_id: String,
        premium: u8,
        side: MatchSide,
        entity_id: Option<i64>,
        opponent_row: bool,
        started: Option<i64>,
        live_cost: Option<i64>,
    },
}

fn spawn_pool_job(ctx: OverlayCtx, revision: (Option<u64>, u64), job: AsyncPoolJob) {
    leptos::task::spawn_local(async move {
        let detail = match &job {
            AsyncPoolJob::Counter {
                counter_id, query, ..
            } => fetch_counter_preview(*counter_id, query.clone())
                .await
                .map(Rc::new),
            AsyncPoolJob::HoverRow { target, .. } => {
                fetch_details(
                    revision,
                    target.card_id.clone(),
                    u8::try_from(target.premium.unwrap_or(0)).unwrap_or(0),
                    target.context.clone(),
                    target.opponent_row,
                )
                .await
            }
            AsyncPoolJob::LiveHand(hand) => {
                let context = (!hand.preview.drawer_static_only).then_some(CardQueryContext {
                    side: MatchSide::Opp,
                    entity_id: Some(hand.query.entity),
                    match_started_at: hand.query.started,
                });
                fetch_details(revision, hand.fetch_cid.clone(), 0, context, false).await
            }
            AsyncPoolJob::PinnedRow {
                card_id,
                premium,
                side,
                entity_id,
                opponent_row,
                started,
                ..
            } => {
                fetch_details(
                    revision,
                    card_id.clone(),
                    *premium,
                    started.map(|match_started_at| CardQueryContext {
                        side: *side,
                        entity_id: *entity_id,
                        match_started_at,
                    }),
                    *opponent_row,
                )
                .await
            }
        };
        finish_pool_job(ctx, revision, job, detail);
    });
}

fn finish_hover_request(request: u64) -> bool {
    with_state(|s| {
        if s.opp_request != request {
            return false;
        }
        s.opp_fetching = false;
        true
    })
    .unwrap_or(false)
}

#[inline(never)]
fn finish_pool_job(
    ctx: OverlayCtx,
    revision: (Option<u64>, u64),
    job: AsyncPoolJob,
    detail: Option<Rc<CardDetailVM>>,
) {
    match job {
        AsyncPoolJob::Counter {
            request,
            counter_id,
            query,
            badge_version,
        } => {
            if !finish_hover_request(request) {
                return;
            }
            if match_started(ctx) != Some(query.match_started_at) {
                close_hover();
                return;
            }
            let detail = detail.filter(|d| d.query_side == Some(query.side));
            let fixed = counter_id == hm_contract::counters::SpecialCounterId::Excavate
                && detail
                    .as_ref()
                    .and_then(|d| d.condition.as_ref())
                    .is_some_and(|p| {
                        matches!(
                            p.title_key.as_deref(),
                            Some("pop.nextExcavate1" | "pop.nextExcavate2" | "pop.nextExcavate3")
                        )
                    });
            let panels = detail.map_or_else(Vec::new, |d| groups(ctx, &d));
            let is_empty = panels.is_empty();
            let intel = if is_empty {
                Vec::new()
            } else {
                counter_intel_rows(ctx, query.side, counter_id)
            };
            let _ = with_state(|s| {
                s.fixed_excavate = if fixed {
                    badge_version.map(|b| *b)
                } else {
                    None
                };
                s.opp_main = None;
                if s.opp != panels || s.opp_intel != intel {
                    s.opp_intel = intel;
                    s.opp = panels;
                    render_pool_dom(s);
                }
            });
            if is_empty {
                let sel = format!("{}:hover", counter_selector(query.side, counter_id));
                if let Some(badge) =
                    crate::bridge::document().and_then(|d| d.query_selector(&sel).ok().flatten())
                {
                    crate::tip::hover(badge);
                }
            }
            if pool_revision(ctx) != revision {
                sync_counter(counter_id, query);
            }
        }
        AsyncPoolJob::HoverRow { request, target } => {
            if !finish_hover_request(request) {
                return;
            }
            if ROW_HOVER.with_borrow(|last| last.as_ref() != Some(&target)) {
                return;
            }
            apply_row_detail(ctx, &target, detail.as_deref());
            if pool_revision(ctx) != revision {
                sync_row_hover(Some(target));
            }
        }
        AsyncPoolJob::LiveHand(hand) => {
            let LiveHandJob {
                pinned,
                request,
                query,
                fetch_cid,
                preview,
                mut panels,
                mut intel,
                main_card,
            } = *hand;
            if pinned {
                let _ = append_live_hand_detail(
                    ctx,
                    &preview,
                    detail.as_deref(),
                    &mut panels,
                    &mut intel,
                );
                let next_main = resolve_live_hand_main(
                    detail.as_deref(),
                    &preview,
                    main_card,
                    &fetch_cid,
                    &query.card_id,
                );
                let active = with_state(|s| {
                    let Some(panel) = s.played.as_mut().filter(|p| p.request == request) else {
                        return false;
                    };
                    panel.fetching = false;
                    panel.fetched_revision = Some(revision);
                    panel.main_card = next_main;
                    s.played_content = PlayedContent::Ready {
                        groups: panels,
                        intel,
                    };
                    render_pool_dom(s);
                    true
                })
                .unwrap_or(false);
                if active && pool_revision(ctx) != revision {
                    refresh_played();
                }
            } else {
                if !finish_hover_request(request) {
                    return;
                }
                if !QUERY.with_borrow(|last| {
                    last.as_ref()
                        .is_some_and(|(q, data)| q == &query && **data == *preview)
                }) || current(ctx, &query).as_ref() != Some(preview.as_ref())
                {
                    return;
                }
                if let Some(d) = detail.as_deref().filter(|_| preview.known_main) {
                    let query_ctx = CardQueryContext {
                        side: MatchSide::Opp,
                        entity_id: Some(query.entity),
                        match_started_at: query.started,
                    };
                    let is_mem_opp = with_state_ref(|s| s.mem_opp_hand_active).unwrap_or(false);
                    if is_mem_opp {
                        crate::overlay::synergy::apply_mem_opp_hover(
                            ctx,
                            Some((&fetch_cid, Some(query_ctx), d)),
                        );
                    } else {
                        crate::overlay::synergy::apply_ui_hover(
                            ctx,
                            Some((&fetch_cid, Some(query_ctx), d)),
                        );
                    }
                }
                let fixed_loaded = append_live_hand_detail(
                    ctx,
                    &preview,
                    detail.as_deref(),
                    &mut panels,
                    &mut intel,
                );
                let next_main = resolve_live_hand_main(
                    detail.as_deref(),
                    &preview,
                    main_card,
                    &fetch_cid,
                    &query.card_id,
                );
                let _ = with_state(|s| {
                    s.fixed_shift_loaded = fixed_loaded;
                    if s.opp != panels || s.opp_intel != intel || s.opp_main != next_main {
                        s.opp_main = next_main;
                        s.opp_intel = intel;
                        s.opp = panels;
                        render_pool_dom(s);
                    }
                });
                if pool_revision(ctx) != revision {
                    sync_opponent(Some(query));
                }
            }
        }
        AsyncPoolJob::PinnedRow {
            request,
            card_id,
            premium,
            started,
            live_cost,
            ..
        } => {
            let still_active =
                with_state_ref(|s| s.played.as_ref().is_some_and(|p| p.request == request))
                    .unwrap_or(false);
            if !still_active {
                return;
            }
            if match_started(ctx) != started {
                close_played();
                return;
            }
            let next_main = detail.as_deref().and_then(|d| {
                d.card.as_ref().map(|c| {
                    MainCard::from_lite(
                        c,
                        live_cost,
                        (premium > 0).then_some(i64::from(premium)),
                        &card_id,
                    )
                    .with_assemble(d.assemble.clone())
                })
            });
            let content =
                detail
                    .as_deref()
                    .map_or(PlayedContent::Unavailable, |d| PlayedContent::Ready {
                        groups: groups(ctx, d),
                        intel: detail_intel_rows(ctx, d),
                    });
            let active = with_state(|s| {
                let Some(panel) = s.played.as_mut().filter(|p| p.request == request) else {
                    return false;
                };
                panel.fetching = false;
                panel.fetched_revision = Some(revision);
                if let Some(m) = next_main {
                    panel.main_card = Some(m);
                }
                let should_update = s.played_content != content
                    && (!matches!(content, PlayedContent::Unavailable)
                        || matches!(s.played_content, PlayedContent::Loading));
                if should_update {
                    s.played_content = content;
                    render_pool_dom(s);
                }
                true
            })
            .unwrap_or(false);
            if active && pool_revision(ctx) != revision {
                refresh_played();
            }
        }
    }
}

#[inline(never)]
fn apply_row_detail(
    ctx: OverlayCtx,
    target: &RowHover,
    detail: Option<&hm_contract::types::CardDetailVM>,
) {
    if let Some(detail) = detail {
        crate::overlay::synergy::apply_ui_hover(
            ctx,
            Some((&target.card_id, target.context.clone(), detail)),
        );
        let panels = groups(ctx, detail);
        let intel = detail_intel_rows(ctx, detail);
        let main_card = detail.card.as_ref().map(|c| {
            MainCard::from_lite(c, target.cost, target.premium, &target.card_id)
                .with_assemble(detail.assemble.clone())
        });
        let _ = with_state(|s| {
            if s.opp != panels || s.opp_intel != intel || s.opp_main != main_card {
                s.opp = panels;
                s.opp_intel = intel;
                s.opp_main = main_card;
                render_pool_dom(s);
            }
        });
    } else {
        crate::overlay::synergy::apply_ui_hover(ctx, None);
        let _ = with_state(|s| {
            if s.has_opp_content() {
                s.opp.clear();
                s.opp_intel.clear();
                s.opp_main = None;
                render_pool_dom(s);
            }
        });
    }
}

fn counter_intel_rows(
    ctx: OverlayCtx,
    side: MatchSide,
    counter_id: hm_contract::counters::SpecialCounterId,
) -> Vec<(String, String)> {
    let badge_side = match side {
        MatchSide::Me => hm_contract::counters::CounterSide::Mine,
        MatchSide::Opp => hm_contract::counters::CounterSide::Opp,
    };
    let lang = ctx.frame.lang.get_untracked();
    ctx.frame.badges.with_untracked(|badges| {
        let Some(b) = badges
            .iter()
            .find(|b| b.side == badge_side && b.id == counter_id)
        else {
            return Vec::new();
        };
        let label = crate::ui_text::render(ctx.tr, &b.label, &lang);
        let value = crate::ui_text::render(ctx.tr, &b.text, &lang);
        let tip = crate::ui_text::render(ctx.tr, &b.tip, &lang);
        let mut rows = Vec::with_capacity(2);
        if !label.is_empty() || !value.is_empty() {
            rows.push((label, value));
        }
        if let Some((_, desc)) = tip.split_once('\n') {
            let desc = desc.trim();
            if !desc.is_empty() {
                rows.push((String::new(), desc.to_owned()));
            }
        }
        rows
    })
}

pub(super) fn sync_counter(
    counter_id: hm_contract::counters::SpecialCounterId,
    query: CardQueryContext,
) {
    let Some(ctx) = current_ctx() else { return };
    let revision = pool_revision(ctx);
    let side = match query.side {
        MatchSide::Me => hm_contract::counters::CounterSide::Mine,
        MatchSide::Opp => hm_contract::counters::CounterSide::Opp,
    };
    let badge_version = ctx.frame.badges.with_untracked(|badges| {
        badges
            .iter()
            .find(|b| b.side == side && b.id == counter_id)
            .map(|b| (b.text.clone(), revision.1))
    });
    let target = (counter_id, query.clone());
    let changed = EXCAVATE.with_borrow(|slot| slot.as_ref() != Some(&target));
    let request = with_state(|s| {
        if !changed && badge_version.is_some() && s.fixed_excavate == badge_version {
            return None;
        }
        if changed {
            s.fixed_excavate = None;
            s.bump_opp_view();
            QUERY.with_borrow_mut(|slot| {
                slot.take();
            });
            ROW_HOVER.with_borrow_mut(|slot| {
                slot.take();
            });
            EXCAVATE.with_borrow_mut(|slot| *slot = Some(target));
            if s.has_opp_content() {
                s.opp.clear();
                s.opp_intel.clear();
                s.opp_main = None;
                render_pool_dom(s);
            }
        } else if s.opp_fetching || s.opp_revision == Some(revision) {
            return None;
        }
        s.opp_request = s.opp_request.wrapping_add(1);
        s.opp_revision = Some(revision);
        s.opp_fetching = true;
        Some(s.opp_request)
    })
    .flatten();
    // 必须在 `STATE` 可变借用释放后再撤销协同高亮：`apply_ui_hover(ctx, None)` 会触发 `repaint` → 回读 `STATE`。
    if changed {
        crate::overlay::synergy::apply_ui_hover(ctx, None);
    }
    if let Some(request) = request {
        spawn_pool_job(
            ctx,
            revision,
            AsyncPoolJob::Counter {
                request,
                counter_id,
                query,
                badge_version: badge_version.map(Box::new),
            },
        );
    }
}

pub(super) fn sync_row_hover(row: Option<RowHover>) {
    let Some(ctx) = current_ctx() else { return };
    let changed = ROW_HOVER.with_borrow_mut(|last| {
        if *last == row {
            return false;
        }
        last.clone_from(&row);
        true
    });
    let revision = pool_revision(ctx);
    let request = with_state(|s| {
        if !changed && (s.opp_fetching || s.opp_revision == Some(revision)) {
            return None;
        }
        if changed {
            s.bump_opp_view();
        }
        s.opp_request = s.opp_request.wrapping_add(1);
        s.opp_fetching = false;
        Some(s.opp_request)
    })
    .flatten();
    let Some(request) = request else { return };
    let Some(target) = row else {
        let _ = with_state(|s| {
            if s.has_opp_content() {
                s.opp.clear();
                s.opp_intel.clear();
                s.opp_main = None;
                render_pool_dom(s);
            }
        });
        crate::overlay::synergy::apply_ui_hover(ctx, None);
        return;
    };
    let prem_u8 = u8::try_from(target.premium.unwrap_or(0)).unwrap_or(0);
    if let Some(hit) = peek_cached_details(
        revision,
        &target.card_id,
        prem_u8,
        target.context.as_ref(),
        target.opponent_row,
    ) {
        let _ = with_state(|s| {
            s.opp_revision = Some(revision);
            s.opp_fetching = false;
        });
        apply_row_detail(ctx, &target, Some(&hit));
        return;
    }
    let _ = with_state(|s| {
        if changed {
            let next_main = (!target.card_name.is_empty()).then(|| MainCard {
                card_id: target.card_id.clone(),
                name: target.card_name.clone(),
                cost: target.cost,
                premium: target.premium,
                lite: None,
                assemble: None,
            });
            if !s.opp.is_empty() || !s.opp_intel.is_empty() || s.opp_main != next_main {
                s.opp.clear();
                s.opp_intel.clear();
                s.opp_main = next_main;
                render_pool_dom(s);
            }
        }
        s.opp_revision = Some(revision);
        s.opp_fetching = true;
    });
    spawn_pool_job(ctx, revision, AsyncPoolJob::HoverRow { request, target });
}

pub(super) fn sync_opponent(query: Option<Query>) {
    let Some(ctx) = current_ctx() else { return };
    let active = query.and_then(|query| {
        let preview = Rc::new(current(ctx, &query)?);
        Some((query, preview))
    });
    let same_target = QUERY.with_borrow(|last| match (last.as_ref(), active.as_ref()) {
        (Some((a, _)), Some((b, _))) => a == b,
        _ => false,
    });
    let changed = QUERY.with_borrow_mut(|last| {
        if *last == active {
            return false;
        }
        last.clone_from(&active);
        true
    });
    let revision = pool_revision(ctx);
    let request = with_state(|s| {
        if changed {
            s.fixed_shift_loaded = false;
            if !same_target {
                s.bump_opp_view();
            }
        } else {
            let refreshable = active.as_ref().is_some_and(|(_, p)| {
                p.live
                    && p.cards.as_ref().is_none_or(Vec::is_empty)
                    && (p.fixed_shift.is_none() || !s.fixed_shift_loaded)
            });
            if !refreshable || s.opp_fetching || s.opp_revision == Some(revision) {
                return None;
            }
        }
        s.opp_request = s.opp_request.wrapping_add(1);
        s.opp_fetching = false;
        Some(s.opp_request)
    })
    .flatten();
    let Some(request) = request else { return };
    let Some((q, preview)) = active else {
        let was_mem = with_state(|s| {
            let was_mem = std::mem::replace(&mut s.mem_opp_hand_active, false);
            if s.has_opp_content() {
                s.opp.clear();
                s.opp_intel.clear();
                s.opp_main = None;
                render_pool_dom(s);
            }
            was_mem
        })
        .unwrap_or(false);
        if was_mem {
            crate::overlay::synergy::clear_mem_opp_hover();
        }
        crate::overlay::synergy::apply_ui_hover(ctx, None);
        return;
    };
    let mem_active = with_state_ref(|s| s.mem_opp_hand_active).unwrap_or(false);
    apply_hover_cleanup(ctx, opp_switch_cleanup(changed, same_target, mem_active));
    let main_card = preview.main_card.clone();
    let intel = preview.intel.clone();
    let panels = build_preview_groups(ctx, q.side, &preview);
    let has_static_cards = preview.cards.as_ref().is_some_and(|c| !c.is_empty());
    let needs_live = !has_static_cards
        && preview.live
        && (!q.card_id.is_empty() || preview.anchor_card_id.is_some());
    let needs_drawer =
        preview.drawer_static_only && main_card.as_ref().is_some_and(|m| !m.card_id.is_empty());
    if needs_live || needs_drawer {
        let fetch_cid = if needs_drawer {
            main_card
                .as_ref()
                .map(|m| m.card_id.clone())
                .unwrap_or_default()
        } else if q.card_id.is_empty() {
            preview.anchor_card_id.clone().unwrap_or_default()
        } else {
            q.card_id.clone()
        };
        let _ = with_state(|s| {
            if changed {
                s.opp_main.clone_from(&main_card);
                s.opp_intel.clone_from(&intel);
                s.opp.clone_from(&panels);
                render_pool_dom(s);
            }
            s.opp_revision = Some(revision);
            s.opp_fetching = true;
        });
        spawn_pool_job(
            ctx,
            revision,
            AsyncPoolJob::LiveHand(Box::new(LiveHandJob {
                pinned: false,
                request,
                query: q,
                fetch_cid,
                preview,
                panels,
                intel,
                main_card,
            })),
        );
    } else {
        let _ = with_state(|s| {
            s.opp_main = main_card;
            s.opp_intel = intel;
            s.opp = panels;
            render_pool_dom(s);
        });
    }
}

#[cfg(test)]
mod hover_cleanup_tests {
    use super::*;

    #[test]
    fn drill_promotion_and_opp_switch_cleanup_cover_mem_and_ui_channels_symmetrically() {
        // R17-01：从内存态悬停晋升为 pinned（含 panel.card_id == child_id 早退）必须清 mem_opp_hover；
        // 从 UI 态 QUERY / ROW_HOVER 晋升必须清 ui_hover（绝不遗留 ui_hover 卡死 repaint）；
        // 已是 pinned 态再点击子卡则不触发额外清理。
        assert_eq!(
            drill_promotion_cleanup(true, false),
            HoverCleanup::ClearMemOpp
        );
        assert_eq!(
            drill_promotion_cleanup(true, true),
            HoverCleanup::ClearMemOpp
        );
        assert_eq!(drill_promotion_cleanup(false, true), HoverCleanup::ClearUi);
        assert_eq!(drill_promotion_cleanup(false, false), HoverCleanup::None);

        // R17-02：sync_opponent 切换到不同对手手牌时，内存态清 mem_opp_hover，UI 态清 ui_hover；
        // 同目标或未变化不清空。
        assert_eq!(
            opp_switch_cleanup(true, false, true),
            HoverCleanup::ClearMemOpp
        );
        assert_eq!(
            opp_switch_cleanup(true, false, false),
            HoverCleanup::ClearUi
        );
        assert_eq!(opp_switch_cleanup(true, true, false), HoverCleanup::None);
        assert_eq!(opp_switch_cleanup(false, false, false), HoverCleanup::None);
    }
}
