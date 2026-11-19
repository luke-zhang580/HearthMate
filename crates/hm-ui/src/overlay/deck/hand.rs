//! Live hand cards in the deck panel, keyed by entity so duplicate copies stay distinct.

use leptos::prelude::*;

use super::super::ctx::{overlay_card_row, overlay_row_style, times, PanelName, RowExtra};
use super::super::layout::request_refit;
use super::{follow, follow_slice, DeckEnv};
use crate::components::card_row::{card_id_opt, CardRowData, RowMark};

#[component]
pub(super) fn OwnHand(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live } = env;
    let tr = ctx.tr;
    let keys = follow(live, move || {
        ctx.frame.deck.with(|deck| {
            deck.as_ref()
                .and_then(|deck| deck.hand.as_ref())
                .into_iter()
                .flatten()
                .map(|card| card.entity_id)
                .collect::<Vec<_>>()
        })
    });
    let count = follow(live, move || {
        let known = i64::try_from(keys.with(Vec::len)).unwrap_or(i64::MAX);
        if ctx.frame.game.with(|g| g.as_ref().is_some_and(|g| g.in_game)) {
            ctx.frame
                .deck
                .with(|deck| deck.as_ref().map_or(known, |d| d.hand_size.max(known)))
        } else {
            0
        }
    });
    let missing = Memo::new(move |_| {
        count
            .get()
            .saturating_sub(i64::try_from(keys.with(Vec::len)).unwrap_or(i64::MAX))
    });
    let shown = Memo::new(move |_| count.get() > 0);
    move || shown.get().then(|| view! {
        <details class="own-hand-section" style:order="4" on:toggle=move |_| request_refit(PanelName::Deck)>
            <summary class="sep">
                {move || tr.fmt("overlay.myHandCount", &[("n", &count.get().to_string())])}
            </summary>
            <For each=move || keys.get() key=|entity| *entity
                children=move |entity| view! { <OwnHandRow env=env entity=entity/> }/>
            {move || (missing.get() > 0).then(|| view! {
                <div class="row unknown">
                    <div class="shade"></div>
                    <div class="gem r-unknown back"></div>
                    <div class="name"><span>{tr.t("overlay.myHandUnknown")}</span></div>
                    <div class="cnt">{move || times(missing.get())}</div>
                </div>
            })}
        </details>
    })
}

#[component]
fn OwnHandRow(env: DeckEnv, entity: i64) -> impl IntoView {
    let tr = env.ctx.tr;
    let card = follow_slice(env, move |deck| {
        deck.hand
            .as_ref()?
            .iter()
            .find(|card| card.entity_id == entity)
    });
    move || {
        card.get().map(|card| {
            let mut marks: Vec<_> = env.ctx.frame.lang.with(|lang| {
                super::rows::condition_mark(tr, lang, card.condition_met.as_ref())
            }).into_iter().collect();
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
                        .cost.zip(card.base_cost)
                        .map_or_else(String::new, |(cost, base)| format!("{cost} ← {base}")),
                    marks,
                    ..CardRowData::default()
                },
                overlay_row_style(),
                RowExtra {
                    flag: ("data-card-zone", Some("hand")),
                    entity_id: Some(entity),
                    hand_position: card.pos,
                    ..RowExtra::default()
                },
            )
        })
    }
}
