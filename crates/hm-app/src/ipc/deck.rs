//! 我方 / 对手卡组导入与卡组库 CRUD（TS `mainIpcHandlers.registerDeckIpc`）。
//!
//! 卡组码编解码与卡组分析在 hm-core / hm-data（W1-rules / W1-cards-cloud），
//! 本波次只把 ACL、校验与返回形状落地；业务调用点用 `// W2:` 标出。

use serde_json::Value;
use tauri::{AppHandle, State, Window};

use crate::context::AppContext;
use crate::guard;
use crate::ipc::{reply, validate};

/// 通道 `import-deck`：手动导入我方卡组（悬浮层也可调，WP-G）。
#[tauri::command]
pub fn import_deck(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    text: Option<Value>,
) -> Value {
    guard!(window, "import-deck");
    let code = validate::parse_deck_text(text.as_ref());
    // W2: hm_core::tracker::Tracker::import_deck（占位实现恒回 unavailable）
    let err = ctx.with(|c| c.tracker.import_deck(&code));
    if err.is_none() {
        crate::app::broadcast(&app);
    }
    reply::import_result(err.as_deref())
}

/// 通道 `clear-deck`：清掉手动卡组，回到自动识别。
#[tauri::command]
pub fn clear_deck(app: AppHandle, window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "clear-deck");
    // W2: hm_core::tracker::Tracker::clear_manual_deck
    ctx.with(|c| c.tracker.clear_manual_deck());
    crate::app::broadcast(&app);
    // TS handler 无返回值（undefined），这里是 null——JSON 上等价
    Value::Null
}

/// 通道 `import-opp-deck`：手动导入对手卡组。
#[tauri::command]
pub fn import_opp_deck(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    text: Option<Value>,
) -> Value {
    guard!(window, "import-opp-deck");
    let code = validate::parse_deck_text(text.as_ref());
    // W2: hm_core::tracker::Tracker::import_opponent_deck
    let err = ctx.with(|c| c.tracker.import_opponent_deck(&code));
    if err.is_none() {
        crate::app::broadcast(&app);
    }
    reply::import_result(err.as_deref())
}

/// 通道 `clear-opp-deck`。
#[tauri::command]
pub fn clear_opp_deck(app: AppHandle, window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "clear-opp-deck");
    // W2: hm_core::tracker::Tracker::clear_opponent_deck
    ctx.with(|c| c.tracker.clear_opponent_deck());
    crate::app::broadcast(&app);
    Value::Null
}

/// 通道 `deck-lib-list`：卡组库列表（只读，悬浮层也可调，WP-G）。
#[tauri::command]
pub fn deck_lib_list(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "deck-lib-list");
    // W2: hm_data::decklib::DeckLibrary::list
    Value::Array(ctx.with(|c| c.deck_lib.list()))
}

/// 通道 `analyze-deck`：解码卡组码后算曲线 / 类型 / 尘 / 符文；失败返回 `null`。
#[tauri::command]
pub fn analyze_deck(window: Window, _ctx: State<'_, AppContext>, code: Option<Value>) -> Value {
    guard!(window, "analyze-deck");
    let _code = validate::parse_deck_text(code.as_ref());
    // W2: hm_data::cards + hm_core::deckstring → deckAnalysis
    Value::Null
}

/// 通道 `deck-lib-save`：新增一条卡组库记录。
#[tauri::command]
pub fn deck_lib_save(window: Window, _ctx: State<'_, AppContext>, payload: Option<Value>) -> Value {
    guard!(window, "deck-lib-save");
    let Some(_parsed) = validate::parse_deck_lib_save(payload.as_ref()) else {
        return reply::invalid();
    };
    // W2: hm_data::decklib::DeckLibrary::save
    reply::unavailable()
}

/// 通道 `deck-lib-update`：按 id 局部更新。
#[tauri::command]
pub fn deck_lib_update(
    window: Window,
    _ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> Value {
    guard!(window, "deck-lib-update");
    let Some(_parsed) = validate::parse_deck_lib_update(payload.as_ref()) else {
        return reply::invalid();
    };
    // W2: hm_data::decklib::DeckLibrary::update → ipc::reply::ok_or_not_found
    reply::unavailable()
}

/// 通道 `deck-lib-delete`。
#[tauri::command]
pub fn deck_lib_delete(window: Window, _ctx: State<'_, AppContext>, id: Option<Value>) -> Value {
    guard!(window, "deck-lib-delete");
    let id = validate::parse_card_id(id.as_ref());
    if id.is_empty() {
        return reply::invalid();
    }
    // W2: hm_data::decklib::DeckLibrary::delete → ipc::reply::ok_flag
    reply::unavailable()
}

/// 通道 `deck-lib-save-current`：把当前追踪到的卡组存进库。
#[tauri::command]
pub fn deck_lib_save_current(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "deck-lib-save-current");
    // 当前没有卡组时 TS 回 ipcNoDeck；占位期 tracker 恒无卡组，语义正确
    let has_deck = ctx.with(|c| c.tracker.deck_code().is_some());
    if !has_deck {
        return reply::no_deck();
    }
    // W2: hm_data::decklib::DeckLibrary::save_current
    reply::unavailable()
}

/// 通道 `encode-deck`：组卡器把草稿编成卡组码。
#[tauri::command]
pub fn encode_deck(window: Window, _ctx: State<'_, AppContext>, deck: Option<Value>) -> Value {
    guard!(window, "encode-deck");
    let Some(_parsed) = validate::parse_encode_deck(deck.as_ref()) else {
        return reply::invalid();
    };
    // W2: hm_core::deckstring::encode
    reply::unavailable()
}

/// 通道 `decode-deck`：组卡器载入已有卡组码。
#[tauri::command]
pub fn decode_deck(window: Window, _ctx: State<'_, AppContext>, code: Option<Value>) -> Value {
    guard!(window, "decode-deck");
    let text = validate::parse_deck_text(code.as_ref());
    if text.trim().is_empty() {
        return reply::bad_code();
    }
    // W2: hm_core::deckstring::decode → { format, heroes, cards }
    reply::bad_code()
}
