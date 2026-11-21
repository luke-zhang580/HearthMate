//! Live hand cards in the deck panel, keyed by entity so duplicate copies stay distinct.

use hm_contract::types::OwnHandCardVM;
use leptos::prelude::*;

use super::super::ctx::{
    overlay_card_row, overlay_row_style, times, OverlayCtx, PanelName, RowExtra,
};
use super::super::layout::request_refit;
use super::{follow, DeckEnv};
use crate::components::card_row::{card_id_opt, CardRowData, RowMark};

#[component]
pub(super) fn OwnHand(env: DeckEnv) -> AnyView {
    let DeckEnv { ctx, live } = env;
    let tr = ctx.tr;
    let state = follow(live, move || {
        let cards = ctx.frame.deck.with(|deck| {
            deck.as_ref()
                .and_then(|deck| deck.hand.clone())
                .unwrap_or_default()
        });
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
            <details class="own-hand-section" style:order="4" on:toggle=move |_| request_refit(PanelName::Deck)>
                <summary class="sep">
                    {move || tr.fmt("overlay.myHandCount", &[("n", &state.with(|(_, c)| *c).to_string())])}
                </summary>
                {move || {
                    state
                        .with(|(cards, _)| cards.clone())
                        .into_iter()
                        .map(|card| own_hand_row(ctx, card))
                        .collect_view()
                }}
                {move || {
                    let missing = state.with(|(cards, count)| {
                        count.saturating_sub(i64::try_from(cards.len()).unwrap_or(i64::MAX))
                    });
                    (missing > 0).then(|| view! {
                        <div class="row unknown">
                            <div class="shade"></div>
                            <div class="gem r-unknown back"></div>
                            <div class="name"><span>{tr.t("overlay.myHandUnknown")}</span></div>
                            <div class="cnt">{times(missing)}</div>
                        </div>
                    })
                }}
            </details>
        })
    })
    .into_any()
}

#[inline(never)]
fn own_hand_row(ctx: OverlayCtx, card: OwnHandCardVM) -> AnyView {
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
        Some((
            "i-sparkle",
            tr.fmt("overlay.createdBy", &[("name", creator)]),
        ))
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
    overlay_card_row(
        CardRowData {
            card_id: card_id_opt(&card.card_id),
            name: card.name,
            cost: card.cost.unwrap_or(-1),
            rarity: card.rarity,
            right: card
                .cost
                .zip(card.base_cost)
                .map_or_else(String::new, |(cost, base)| format!("{cost} ← {base}")),
            marks,
            ..CardRowData::default()
        },
        overlay_row_style(),
        RowExtra {
            flag: (crate::overlay::synergy::attrs::CARD_ZONE, Some("hand")),
            entity_id: Some(card.entity_id),
            hand_position: card.pos,
            ..RowExtra::default()
        },
    )
    .into_any()
}
