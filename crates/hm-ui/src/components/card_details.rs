use hm_contract::ipc::IpcReply;
use hm_contract::types::{CardDetailVM, CardQueryContext};
use serde::Serialize;

/// get-card-details 的具名请求：cardId、premium 与可选对局 context。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CardDetailsArgs {
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
}

pub(crate) async fn fetch_details(
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
) -> Option<CardDetailVM> {
    let args = CardDetailsArgs {
        card_id,
        premium,
        context,
    };
    match crate::bridge::cmd_reply_with("get_card_details", &args, crate::tree_de::card_detail)
        .await
    {
        Ok(IpcReply::Data(detail)) => detail,
        Ok(IpcReply::Failed(_)) | Err(_) => None,
    }
}
