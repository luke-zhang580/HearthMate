use std::cell::RefCell;
use std::rc::Rc;

use hm_contract::ipc::IpcReply;
use hm_contract::types::{CardDetailVM, CardQueryContext};

const DETAIL_CACHE_CAP: usize = 32;

#[derive(Clone, PartialEq)]
struct DetailCacheKey {
    power_revision: u64,
    cards_revision: u64,
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
    opponent_row: bool,
}

thread_local! {
    static DETAIL_CACHE: RefCell<Vec<(DetailCacheKey, Rc<CardDetailVM>)>> = const { RefCell::new(Vec::new()) };
}

/// 同步探测当前对局修订号下的已缓存卡牌详情：以 `Rc` 共享避免整棵 `CardDetailVM` 深克隆代码体积与开销。
#[inline(never)]
pub(crate) fn peek_cached_details(
    revision: (Option<u64>, u64),
    card_id: &str,
    premium: u8,
    context: Option<&CardQueryContext>,
    opponent_row: bool,
) -> Option<Rc<CardDetailVM>> {
    let power_revision = revision.0?;
    DETAIL_CACHE.with_borrow_mut(|entries| {
        let pos = entries.iter().position(|(k, _)| {
            k.power_revision == power_revision
                && k.cards_revision == revision.1
                && k.card_id == card_id
                && k.premium == premium
                && k.context.as_ref() == context
                && k.opponent_row == opponent_row
        })?;
        let item = entries.remove(pos);
        let out = Rc::clone(&item.1);
        entries.push(item);
        Some(out)
    })
}

#[inline(never)]
fn store_cached_details(
    revision: (Option<u64>, u64),
    args: &CardDetailsArgs,
    detail: &Rc<CardDetailVM>,
) {
    let Some(power_revision) = revision.0 else {
        return;
    };
    if detail.card.is_none() {
        return;
    }
    let key = DetailCacheKey {
        power_revision,
        cards_revision: revision.1,
        card_id: args.card_id.clone().unwrap_or_default(),
        premium: args.premium.unwrap_or(0),
        context: args.context.clone(),
        opponent_row: args.opponent_row.unwrap_or(false),
    };
    DETAIL_CACHE.with_borrow_mut(|entries| {
        if let Some(pos) = entries.iter().position(|(k, _)| *k == key) {
            entries.remove(pos);
        } else if entries.len() >= DETAIL_CACHE_CAP {
            entries.remove(0);
        }
        entries.push((key, Rc::clone(detail)));
    });
}

/// `opponent_row` 用于区分公开对手出牌行与带实体或阵营限定的查询。
struct CardDetailsArgs {
    card_id: Option<String>,
    premium: Option<u8>,
    context: Option<CardQueryContext>,
    opponent_row: Option<bool>,
    counter_id: Option<&'static str>,
}

fn card_details_value(args: &CardDetailsArgs) -> serde_json::Value {
    use serde_json::{Map, Value};
    let mut map = Map::new();
    if let Some(id) = &args.card_id {
        map.insert("cardId".to_owned(), Value::String(id.clone()));
    }
    if let Some(p) = args.premium {
        map.insert("premium".to_owned(), Value::from(p));
    }
    if let Some(ctx) = &args.context {
        let mut cm = Map::new();
        let side_str = match ctx.side {
            hm_contract::types::MatchSide::Me => "me",
            hm_contract::types::MatchSide::Opp => "opp",
        };
        cm.insert("side".to_owned(), Value::String(side_str.to_owned()));
        if let Some(eid) = ctx.entity_id {
            cm.insert("entityId".to_owned(), Value::from(eid));
        }
        cm.insert(
            "matchStartedAt".to_owned(),
            Value::from(ctx.match_started_at),
        );
        map.insert("context".to_owned(), Value::Object(cm));
    }
    if let Some(opp_row) = args.opponent_row {
        map.insert("opponentRow".to_owned(), Value::Bool(opp_row));
    }
    if let Some(cid) = args.counter_id {
        map.insert("counterId".to_owned(), Value::String(cid.to_owned()));
    }
    Value::Object(map)
}

#[inline(never)]
async fn invoke_card_details(args: &CardDetailsArgs) -> Option<CardDetailVM> {
    let req = card_details_value(args);
    let reply = crate::bridge::call("get_card_details", req).await.ok()?;
    match crate::bridge::decode_ipc_reply_with(
        "get_card_details",
        &reply,
        crate::tree_de::card_detail,
    ) {
        Ok(IpcReply::Data(detail)) => detail,
        _ => None,
    }
}

pub(crate) async fn fetch_details(
    revision: (Option<u64>, u64),
    card_id: String,
    premium: u8,
    context: Option<CardQueryContext>,
    opponent_row: bool,
) -> Option<Rc<CardDetailVM>> {
    if let Some(hit) =
        peek_cached_details(revision, &card_id, premium, context.as_ref(), opponent_row)
    {
        return Some(hit);
    }
    let args = CardDetailsArgs {
        card_id: Some(card_id),
        premium: Some(premium),
        context,
        opponent_row: Some(opponent_row),
        counter_id: None,
    };
    let detail = invoke_card_details(&args).await?;
    let shared = Rc::new(detail);
    store_cached_details(revision, &args, &shared);
    Some(shared)
}

pub(crate) async fn fetch_counter_preview(
    counter_id: hm_contract::counters::SpecialCounterId,
    context: CardQueryContext,
) -> Option<CardDetailVM> {
    let args = CardDetailsArgs {
        card_id: None,
        premium: None,
        context: Some(context),
        opponent_row: None,
        counter_id: Some(counter_id.as_str()),
    };
    invoke_card_details(&args).await
}
