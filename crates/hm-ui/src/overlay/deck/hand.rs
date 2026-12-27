//! 卡组面板内的我方实时手牌分区：按实体编号区分同名牌，默认展开展示在手费用变化与来源徽章。

use hm_contract::types::OwnHandCardVM;
use leptos::prelude::*;

use super::super::ctx::{
    overlay_card_row, overlay_row_style, times, FoldHead, OverlayCtx, RowExtra,
};
use super::{follow, DeckEnv};
use crate::components::card_row::{
    card_id_opt, row_shell, CardRowData, RowAttrs, RowMark, RowRef, RowSlots,
};

#[component]
pub(super) fn OwnHand(env: DeckEnv) -> AnyView {
    let DeckEnv { ctx, live } = env;
    let tr = ctx.tr;
    let sort_by_zone = crate::state::memo(move |_| {
        ctx.frame
            .settings
            .with(|s| s.as_ref().is_none_or(|x| x.sort_hand_by_zone_order))
    });
    let show_stats_change = crate::state::memo(move |_| {
        ctx.frame
            .settings
            .with(|s| s.as_ref().is_none_or(|x| x.overlay_show_stats_change))
    });
    let state = follow(live, move || {
        let mut cards = ctx.frame.deck.with(|deck| {
            deck.as_ref()
                .and_then(|deck| deck.hand.clone())
                .unwrap_or_default()
        });
        if !sort_by_zone.get() {
            crate::pages::sort_by(&mut cards, |a, b| {
                a.cost
                    .unwrap_or(99)
                    .cmp(&b.cost.unwrap_or(99))
                    .then_with(|| a.name.cmp(&b.name))
                    .then_with(|| a.entity_id.cmp(&b.entity_id))
            });
        }
        let known = i64::try_from(cards.len()).unwrap_or(i64::MAX);
        let count = if ctx
            .frame
            .game
            .with(|g| g.as_ref().is_some_and(|g| g.in_game))
        {
            ctx.frame
                .deck
                .with(|deck| deck.as_ref().map_or(known, |d| d.hand_size.max(known)))
        } else {
            0
        };
        (cards, count)
    });
    (move || {
        state.with(|(_, count)| *count > 0).then(|| view! {
            <div class="own-hand-section" style:order="4">
                <FoldHead key="ownHand".into() class="sep zone-head">
                    <span class="sep-label">
                        {move || tr.fmt("overlay.myHandCount", &[("n", &state.with(|(_, c)| *c).to_string())])}
                    </span>
                </FoldHead>
                {move || {
                    let show_stats = show_stats_change.get();
                    let rows = state
                        .with(|(cards, _)| cards.clone())
                        .into_iter()
                        .map(|card| own_hand_row(ctx, card, show_stats))
                        .collect_view();
                    let missing = state.with(|(cards, count)| {
                        count.saturating_sub(i64::try_from(cards.len()).unwrap_or(i64::MAX))
                    });
                    let unk = (missing > 0).then(|| {
                        row_shell(
                            RowAttrs {
                                class: "row unknown".to_owned(),
                                ..RowAttrs::default()
                            },
                            RowSlots {
                                gem_class: "gem r-unknown back".to_owned(),
                                gem: None,
                                after_gem: None,
                                name: tr.get("overlay.myHandUnknown"),
                                name_tip: None,
                                marks: None,
                                before_cnt: None,
                                cnt: Some(("cnt".to_owned(), times(missing))),
                                tail: None,
                            },
                            RowRef::default(),
                        )
                    });
                    (rows, unk)
                }}
            </div>
        })
    })
    .into_any()
}

#[inline(never)]
fn own_hand_row(ctx: OverlayCtx, card: OwnHandCardVM, show_stats_change: bool) -> AnyView {
    let tr = ctx.tr;
    let mut marks: Vec<_> = ctx
        .frame
        .lang
        .with(|lang| super::rows::condition_mark(tr, lang, card.condition_met.as_ref()))
        .into_iter()
        .collect();
    if card.temporary == Some(true) {
        marks.push(RowMark {
            id: "i-timer".to_owned(),
            label: Some(tr.get("overlay.handTemporaryExpiry")),
            ..RowMark::default()
        });
    }
    let source = if let Some(creator) = card.creator_name.as_deref() {
        Some(("i-gift", tr.fmt("overlay.createdBy", &[("name", creator)])))
    } else if card.acquired == Some(true) {
        Some(("i-gift", tr.get("overlay.myHandAcquired")))
    } else {
        None
    };
    if let Some((icon, label)) = source {
        marks.push(RowMark {
            id: icon.to_owned(),
            label: Some(label),
            ..RowMark::default()
        });
    }
    if card.forged == Some(true) {
        marks.push(RowMark {
            id: "i-forge".to_owned(),
            label: Some(tr.get("legend.mark.forged")),
            ..RowMark::default()
        });
    }
    let (cost_delta, mut tip_kv) = match card.cost.zip(card.base_cost) {
        Some((cost, base)) if cost != base => {
            let delta = if cost < base { -1 } else { 1 };
            (
                delta,
                vec![(tr.get("overlay.previousPrintedCost"), base.to_string())],
            )
        }
        _ => (0, Vec::new()),
    };
    let mut right_parts: Vec<String> = Vec::new();
    if let Some(turns) = card.immolate_turns {
        let t_str = turns.to_string();
        let lbl = tr.fmt("overlay.handImmolate", &[("n", t_str.as_str())]);
        marks.push(RowMark {
            id: "i-timer".to_owned(),
            label: Some(lbl.clone()),
            ..RowMark::default()
        });
        tip_kv.push((tr.get("overlay.handImmolateTitle"), lbl));
        right_parts.push(tr.fmt("overlay.handImmolateShort", &[("n", t_str.as_str())]));
    }
    if show_stats_change {
        if let Some([da, dh]) = card.stat_change {
            let delta_str = format!("{da:+}/{dh:+}");
            tip_kv.push((tr.get("overlay.handStatChange"), delta_str.clone()));
            right_parts.push(delta_str);
        }
    }
    let right = right_parts.join(" ");
    let extra_cls = if card.immolate_turns.is_some() {
        "hand-immolate"
    } else if show_stats_change && card.stat_change.is_some() {
        "hand-stat-mod"
    } else {
        ""
    };
    let mut style = overlay_row_style();
    if !extra_cls.is_empty() {
        style.extra_class = std::borrow::Cow::Borrowed(extra_cls);
    }
    overlay_card_row(
        CardRowData {
            card_id: card_id_opt(&card.card_id),
            name: card.name.clone(),
            cost: card.cost.unwrap_or(-1),
            cost_delta,
            right,
            rarity: card.rarity,
            marks,
            tip_title: (!tip_kv.is_empty()).then_some(card.name),
            tip_kv,
            ..CardRowData::default()
        },
        style,
        RowExtra {
            flag: (crate::overlay::synergy::attrs::CARD_ZONE, Some("hand")),
            entity_id: Some(card.entity_id),
            hand_position: card.pos,
            ..RowExtra::default()
        },
    )
    .into_any()
}
