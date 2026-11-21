use hm_contract::ipc::IpcReply;
use hm_contract::types::{CardDetailVM, CardQueryContext};
use serde::Serialize;

/// `opponent_row` distinguishes a public tracker row from an entity or side-only query.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CardDetailsArgs {
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
    opponent_row: bool,
}

pub(crate) async fn fetch_details(
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
    opponent_row: bool,
) -> Option<CardDetailVM> {
    let args = CardDetailsArgs {
        card_id,
        premium,
        context,
        opponent_row,
    };
    match crate::bridge::cmd_reply_with("get_card_details", &args, crate::tree_de::card_detail)
        .await
    {
        Ok(IpcReply::Data(detail)) => detail,
        Ok(IpcReply::Failed(_)) | Err(_) => None,
    }
}

pub(crate) async fn fetch_excavate_preview(context: CardQueryContext) -> Option<CardDetailVM> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct CounterArgs {
        context: CardQueryContext,
        excavate_counter: bool,
    }
    let args = CounterArgs {
        context,
        excavate_counter: true,
    };
    match crate::bridge::cmd_reply_with("get_card_details", &args, crate::tree_de::card_detail)
        .await
    {
        Ok(IpcReply::Data(detail)) => detail,
        _ => None,
    }
}
