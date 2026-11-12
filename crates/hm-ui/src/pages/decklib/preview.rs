//! Read-only deck lists shared by saved decks and meta decks.

use std::collections::BTreeMap;
use std::sync::Arc;

use hm_contract::ipc::{DecodeDeckReply, DecodedDeckCard};
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use crate::bridge;
use crate::components::card_row::{CardRow, CardRowData};
use crate::i18n::Tr;

#[derive(Clone, Copy)]
pub(super) struct DeckPreview {
    state: RwSignal<Preview>,
    retry: RwSignal<u32>,
}

impl DeckPreview {
    pub(super) fn new(
        card_gen: Memo<String>,
        code: String,
        open: impl Fn() -> bool + 'static,
    ) -> Self {
        let preview = RwSignal::new(Preview::Loading);
        let retry = RwSignal::new(0u32);
        let requested = RwSignal::new(None::<(String, u32)>);
        Effect::new(move |_| {
            if !open() {
                return;
            }
            let key = (card_gen.get(), retry.get());
            if requested.with_untracked(|previous| previous.as_ref() == Some(&key)) {
                return;
            }
            requested.set(Some(key.clone()));
            preview.set(Preview::Loading);
            let code = code.clone();
            spawn_local(async move {
                let result = decode_preview(code).await;
                if requested.try_get_untracked().flatten().as_ref() == Some(&key) {
                    preview.set(result);
                }
            });
        });
        Self {
            state: preview,
            retry,
        }
    }

    pub(super) fn ready(self) -> bool {
        self.state.with(|p| matches!(p, Preview::Ready(_)))
    }

    pub(super) fn body(self, tr: Tr) -> AnyView {
        match self.state.get() {
            Preview::Loading => view! {
                <p class="hint" role="status">{tr.get("metaDecks.previewLoading")}</p>
            }.into_any(),
            Preview::Failed => view! {
                <p class="hint err" role="alert">{tr.get("metaDecks.previewFailed")}</p>
                <button type="button" class="btn secondary" on:click=move |_| self.retry.update(|n| *n += 1)>
                    {tr.get("act.retry")}
                </button>
            }.into_any(),
            Preview::Ready(reply) => preview_list(tr, &reply).into_any(),
        }
    }
}

/// 行上的普通区域可展开，牌表、表单及已有控件各自处理点击。
pub(super) fn is_row_click(event: &web_sys::MouseEvent) -> bool {
    event
        .target()
        .and_then(|target| target.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|el| {
            matches!(
                el.closest("button, summary, [role=menu], .deck-preview, .decklib-edit-form"),
                Ok(None)
            )
        })
}

#[derive(Clone)]
enum Preview {
    Loading,
    Failed,
    Ready(Arc<DecodeDeckReply>),
}

async fn decode_preview(code: String) -> Preview {
    let result = bridge::call("decode-deck", serde_json::json!({ "text": code }))
        .await
        .and_then(|reply| {
            bridge::decode_reply_with("decode-deck", &reply, crate::tree_de::decode_deck)
        });
    match result {
        Ok(reply) if reply.ok && reply.cards.as_ref().is_some_and(|cards| !cards.is_empty()) => {
            Preview::Ready(Arc::new(reply))
        }
        Ok(_) => Preview::Failed,
        Err(err) => {
            bridge::report_error("decode-deck", &err);
            Preview::Failed
        }
    }
}

fn card_name(card: Option<&DecodedDeckCard>, dbf: i64) -> String {
    card.filter(|c| !c.name.is_empty())
        .map_or_else(|| format!("#{dbf}"), |c| c.name.clone())
}

fn preview_card(card: Option<&DecodedDeckCard>, dbf: i64, count: i64) -> AnyView {
    let name = card_name(card, dbf);
    // 卡库缺这张时仍显示牌表记录的编号与张数，费用留空。
    let Some(card) = card.filter(|c| !c.card_id.is_empty()) else {
        return view! {
            <div class="deck-preview-unknown"><span>{name}</span><span>{format!("×{count}")}</span></div>
        }
        .into_any();
    };
    view! {
        <CardRow data=CardRowData {
            cost: card.cost,
            name,
            right: format!("×{count}"),
            card_id: Some(card.card_id.clone()),
            rarity: card.rarity.clone(),
            ..CardRowData::default()
        }/>
    }
    .into_any()
}

fn preview_list(tr: Tr, reply: &DecodeDeckReply) -> impl IntoView {
    let mut cards: Vec<_> = reply.cards.iter().flatten().collect();
    cards.sort_by_key(|&c| (c.card_id.is_empty(), c.cost, c.name.as_str()));
    let total = cards.iter().map(|c| c.count).sum::<i64>().to_string();
    let total = tr.now().format("deck.cards", &[("n", &total)]);
    let rows = cards
        .iter()
        .map(|c| preview_card(Some(c), c.dbf_id, c.count))
        .collect_view();
    let mut groups: BTreeMap<i64, Vec<_>> = BTreeMap::new();
    for side in reply.sideboards.iter().flatten() {
        groups.entry(side.owner).or_default().push(side);
    }
    let sideboards = groups
        .into_iter()
        .map(|(owner, sides)| {
            let name = card_name(cards.iter().copied().find(|c| c.dbf_id == owner), owner);
            let title = format!("{} · {name}", tr.get("deck.sideboard"));
            let rows = sides
                .into_iter()
                .map(|side| {
                    let card = reply
                        .sideboard_cards
                        .iter()
                        .flatten()
                        .find(|c| c.dbf_id == side.card);
                    preview_card(card, side.card, side.count)
                })
                .collect_view();
            view! {
                <h3>{title}</h3>
                <div class="deck-preview-cards">{rows}</div>
            }
        })
        .collect_view();
    view! {
        <h3>{total}</h3>
        <div class="deck-preview-cards">{rows}</div>
        {sideboards}
    }
}
