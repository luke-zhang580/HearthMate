//! 卡库相关命令（TS `mainIpcHandlers.registerCardIpc`）。
//!
//! 卡库本体在 hm-data（W1-cards-cloud）；本波次落 ACL、校验、限流与返回形状。

// Tauri 的**异步**命令一旦带上 `State<'_, _>` 这样的生命周期参数，返回类型就必须是
// `Result<_, E>`（否则 `#[tauri::command]` 展开时借用活不过 future）。我们这几条命令
// 从不返回 `Err`——失败一律走 `reply::*` 的 `{ok:false,error}` 形状，与同步命令一致。
// 因此这里的 `Result<Value, ()>` 是纯粹的类型学噪声，显式豁免。
#![allow(clippy::result_unit_err)]
use std::sync::Mutex;

use serde_json::Value;
use tauri::{AppHandle, State, Window};

use crate::context::AppContext;
use crate::guard;
use crate::ipc::{reply, validate};

/// 卡面详情的**外联**限流（M10）。
///
/// 卡面详情对所有窗口角色开放，且品质卡会触发官网插画外联。悬浮层 hover 一路划过去
/// 就能打出几十次请求，被注入的渲染层更可以拿它当代理刷上游。
/// 限的只是外联那一段：本地卡牌数据照常返回，超额时 UI 退化成无插画。
#[derive(Debug, Default)]
pub struct CardArtLimiter(pub Mutex<validate::RateLimiter>);

/// 通道 `refresh-cards`：重新拉取 / 重建卡库。
#[tauri::command]
pub async fn refresh_cards(window: Window, _ctx: State<'_, AppContext>) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "refresh-cards") {
        return Ok(denied);
    }
    // W2: hm_data::cards::CardsDb::refresh（含 build 探测与 meta 版本抬升）
    Ok(reply::unavailable())
}

/// 通道 `get-card-details`：卡面详情（本地数据 + 可选外联插画）。
#[tauri::command]
pub async fn get_card_details(
    app: AppHandle,
    window: Window,
    card_id: Option<Value>,
    premium: Option<Value>,
) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "get-card-details") {
        return Ok(denied);
    }
    let id = validate::parse_card_id(card_id.as_ref());
    let premium = validate::parse_premium(premium.as_ref());
    if id.is_empty() {
        return Ok(Value::Null);
    }
    // 品质卡才会外联；普通卡不占额度（与 TS 同）
    let _fetch_allowed = premium.is_none() || allow_art_fetch(&app);
    // W2: hm_data::cards::CardsDb::details(id, premium, fetch_allowed)
    Ok(Value::Null)
}

/// 取一次外联额度。限流器装在 `AppHandle` 的托管状态里（每进程一份）。
fn allow_art_fetch(app: &AppHandle) -> bool {
    use tauri::Manager as _;
    let Some(limiter) = app.try_state::<CardArtLimiter>() else {
        // 没装限流器就不放行外联：宁可少一张插画，也不给一条无限制的出网通道
        return false;
    };
    let now = crate::logging::now_ms();
    limiter
        .0
        .lock()
        .map(|mut l| l.allow(now))
        .unwrap_or_else(|poisoned| poisoned.into_inner().allow(now))
}

/// 通道 `toggle-secret`：悬浮层点掉 / 点亮一条奥秘。
#[tauri::command]
pub fn toggle_secret(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    card_id: Option<Value>,
) -> Value {
    guard!(window, "toggle-secret");
    let id = validate::parse_card_id(card_id.as_ref());
    if id.is_empty() {
        return Value::Null;
    }
    // W2-engine：`hm_core::tracker::Tracker::toggle_secret`（经 `TrackerLike`）
    ctx.with(|c| c.tracker.toggle_secret(&id));
    crate::app::broadcast(&app);
    Value::Null
}

/// 通道 `search-cards`：组卡器搜索。
#[tauri::command]
pub fn search_cards(window: Window, _ctx: State<'_, AppContext>, query: Option<Value>) -> Value {
    guard!(window, "search-cards");
    let _q = validate::parse_card_search(query.as_ref());
    // W2: hm_data::cards::CardsDb::search
    Value::Array(Vec::new())
}

/// 通道 `hero-dbf-for-class`：职业 → 默认英雄 dbfId。
#[tauri::command]
pub fn hero_dbf_for_class(
    window: Window,
    _ctx: State<'_, AppContext>,
    card_class: Option<Value>,
) -> Value {
    guard!(window, "hero-dbf-for-class");
    let klass = validate::parse_hero_class(card_class.as_ref());
    if klass.is_empty() {
        return Value::Null;
    }
    // W2: hm_data::cards::CardsDb::hero_dbf_for_class
    Value::Null
}

/// 通道 `get-deck-stats`：某套卡组的本地 / 云端表现。
#[tauri::command]
pub fn get_deck_stats(window: Window, _ctx: State<'_, AppContext>, query: Option<Value>) -> Value {
    guard!(window, "get-deck-stats");
    let _q = validate::parse_deck_stats_query(query.as_ref());
    // W2: hm_data::meta + hm_data::matches
    Value::Null
}
