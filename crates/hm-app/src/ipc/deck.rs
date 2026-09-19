//! 我方 / 对手卡组导入与卡组库 CRUD（TS `mainIpcHandlers.registerDeckIpc`）。
//!
//! 卡组码编解码走 `hm_core::deckstring`，卡组分析走 `hm_data::cards::analysis`
//! （W2-engine 接）；卡组库 CRUD 仍是 `// W2-data:` 占位。
//!
//! | 通道 | 实现 |
//! | --- | --- |
//! | `import-deck` / `import-opp-deck` | `hm_core::tracker::Tracker::{set_active_deck, import_opponent_deck}` |
//! | `clear-deck` / `clear-opp-deck` | 同上的 `clear_*` |
//! | `analyze-deck` | `hm_core::deckstring::decode` + `hm_data::cards::analysis::analyze_deck` |
//! | `encode-deck` / `decode-deck` | `hm_core::deckstring::{encode,decode}_deckstring` |
//! | `deck-lib-*` | **W2-data**（`hm_data::decklib::DeckLibrary`） |
//!
//! # 与 W2-data 合并时要动的三处（本包按波次 1 的 `Ctx` 形态写）
//!
//! W2-data 删掉了 `context::DeckLibLike` / `Ctx::deck_lib`，卡组库改由
//! `AppContext::stores()` 持有。合并后：
//!
//! 1. [`deck_lib_list`]：`c.deck_lib.list()` → `ctx.stores().with_deck_lib(|d| d.list())`
//!    （在 `ctx.with(..)` 闭包**之外**调，`Stores` 在 `Ctx` 锁以外）；
//! 2. [`deck_lib_save_current`]：卡组码仍来自 `TrackerLike::deck_code`，落库那一步走
//!    `Stores::with_deck_lib`；
//! 3. [`cards_db`]：`Engine::cards` → `Stores::cards()` 的不可变快照（见该函数注释）。

use std::sync::Arc;

use serde_json::Value;
use tauri::{AppHandle, State, Window};

use crate::context::AppContext;
use crate::guard;
use crate::ipc::{reply, validate};

/// 共享卡库（引擎持有的那一份）。引擎未装配（占位期 / 测试）时 `None`。
///
/// W2-data: cards —— 合入后改走 `AppContext::stores().cards()`；那边是
/// `Arc<RwLock<CardsDb>>`（load / refresh 要 `&mut`），而 `hm_core::CardsDb::get`
/// 返回 `&CardData`，借用活不过读守卫，所以这里要的是一份**不可变快照 `Arc`**。
fn cards_db(ctx: &State<'_, AppContext>) -> Option<Arc<hm_data::cards::CardsDb>> {
    ctx.with(|c| c.tracker.as_engine().map(crate::engine::Engine::cards))
}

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
    ctx.with(|c| c.tracker.clear_opponent_deck());
    crate::app::broadcast(&app);
    Value::Null
}

/// 通道 `deck-lib-list`：卡组库列表（只读，悬浮层也可调，WP-G）。
#[tauri::command]
pub fn deck_lib_list(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "deck-lib-list");
    // W2-data: `ctx.stores().with_deck_lib(|d| d.list())`（合并须知第 1 条）
    Value::Array(ctx.with(|c| c.deck_lib.list()))
}

/// 通道 `analyze-deck`：解码卡组码后算曲线 / 类型 / 尘 / 符文；失败返回 `null`。
///
/// 口径同 TS：入参允许整段分享文本（`preferredDeckstring` 先抠码），解码失败一律 `null`
/// （不是错误壳——组卡器每敲一个字符都会调它）。
#[tauri::command]
pub fn analyze_deck(window: Window, ctx: State<'_, AppContext>, code: Option<Value>) -> Value {
    guard!(window, "analyze-deck");
    let raw = validate::parse_deck_text(code.as_ref());
    let extracted = hm_core::deckstring::preferred_deckstring(&raw);
    if extracted.trim().is_empty() {
        return Value::Null;
    }
    let Ok(def) = hm_core::deckstring::decode_deckstring(&extracted) else {
        return Value::Null;
    };
    let like = hm_data::cards::analysis::DeckDefinitionLike {
        cards: def.cards.clone(),
        sideboards: def.sideboards.iter().map(|s| (s.card, s.count)).collect(),
    };
    let Some(db) = cards_db(&ctx) else {
        return Value::Null;
    };
    let analysis = hm_data::cards::analysis::analyze_deck(&like, |dbf| db.get_by_dbf(dbf));
    serde_json::to_value(analysis).unwrap_or(Value::Null)
}

/// 通道 `deck-lib-save`：新增一条卡组库记录。
#[tauri::command]
pub fn deck_lib_save(window: Window, _ctx: State<'_, AppContext>, payload: Option<Value>) -> Value {
    guard!(window, "deck-lib-save");
    let Some(_parsed) = validate::parse_deck_lib_save(payload.as_ref()) else {
        return reply::invalid();
    };
    // W2-data: hm_data::decklib::DeckLibrary::save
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
    // W2-data: hm_data::decklib::DeckLibrary::update → ipc::reply::ok_or_not_found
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
    // W2-data: hm_data::decklib::DeckLibrary::delete → ipc::reply::ok_flag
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
    // W2-data: hm_data::decklib::DeckLibrary::save_current
    reply::unavailable()
}

/// 通道 `encode-deck`：组卡器把草稿编成卡组码。
#[tauri::command]
pub fn encode_deck(window: Window, _ctx: State<'_, AppContext>, deck: Option<Value>) -> Value {
    guard!(window, "encode-deck");
    let Some(parsed) = validate::parse_encode_deck(deck.as_ref()) else {
        return reply::bad_data();
    };
    let Some(def) = encode_input(&parsed) else {
        return reply::bad_data();
    };
    match hm_core::deckstring::encode_deckstring(&def) {
        // 编码失败绝不回传原始 message（M10）：deckstring 的错误文本不是 kebab 码，
        // TS `ipcCaughtError` 同样落到 fallback
        Err(e) => {
            tracing::warn!("[ipc] encode-deck 失败：{e}");
            reply::err("error")
        }
        Ok(code) => merge_ok(&[("code", Value::from(code))]),
    }
}

/// `validate::parse_encode_deck` 的输出 → `hm_core::deckstring::DeckDefinition`。
fn encode_input(parsed: &Value) -> Option<hm_core::deckstring::DeckDefinition> {
    let format = parsed.get("format")?.as_f64()?;
    #[allow(clippy::cast_possible_truncation)]
    let format = format as i64;
    let heroes: Vec<i64> = parsed
        .get("heroes")?
        .as_array()?
        .iter()
        .filter_map(Value::as_i64)
        .collect();
    let cards: Vec<(i64, i64)> = parsed
        .get("cards")?
        .as_array()?
        .iter()
        .filter_map(|p| {
            let a = p.as_array()?;
            Some((a.first()?.as_i64()?, a.get(1)?.as_i64()?))
        })
        .collect();
    let sideboards: Vec<hm_core::deckstring::SideboardCard> = parsed
        .get("sideboards")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|r| {
                    Some(hm_core::deckstring::SideboardCard {
                        card: r.get("card")?.as_i64()?,
                        owner: r.get("owner")?.as_i64()?,
                        count: r.get("count")?.as_i64()?,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    Some(hm_core::deckstring::DeckDefinition {
        format,
        heroes,
        cards,
        sideboards,
    })
}

/// 通道 `decode-deck`：组卡器载入已有卡组码。
///
/// **卡牌明细在这里解析**：渲染层只有 dbfId，没有按 dbfId 反查卡库的通道，
/// 让它为一份 30 张的卡组再发 30 次 IPC 不合算。卡库没就绪时 `card` 字段为空，
/// 渲染层照常按 dbfId 建草稿行（只是显示不出名字与费用）。
#[tauri::command]
pub fn decode_deck(window: Window, ctx: State<'_, AppContext>, code: Option<Value>) -> Value {
    guard!(window, "decode-deck");
    let text = validate::parse_deck_text(code.as_ref());
    // 允许粘贴整段分享文本：extract_deckstring 先把卡组码抠出来，再解码
    let Some(extracted) = hm_core::deckstring::extract_deckstring(&text) else {
        return reply::bad_data();
    };
    let def = match hm_core::deckstring::decode_deckstring(&extracted) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("[ipc] decode-deck 失败：{e}");
            return reply::err("error");
        }
    };
    // 卡库没就绪时 `card` 字段留空，渲染层照常按 dbfId 建草稿行
    let db = cards_db(&ctx);
    let look = |dbf: i64| db.as_ref().and_then(|d| d.get_by_dbf(dbf));
    let cards: Vec<Value> = def
        .cards
        .iter()
        .map(|(dbf_id, count)| {
            let card = look(*dbf_id);
            let mut m = serde_json::Map::new();
            m.insert("dbfId".into(), Value::from(*dbf_id));
            m.insert("count".into(), Value::from(*count));
            m.insert(
                "cardId".into(),
                Value::from(card.map_or("", |c| c.id.as_str())),
            );
            m.insert(
                "name".into(),
                Value::from(card.map_or("", |c| c.name.as_str())),
            );
            m.insert("cost".into(), Value::from(card.map_or(0, |c| c.cost)));
            if let Some(r) = card
                .and_then(|c| c.rarity.as_deref())
                .filter(|r| !r.is_empty())
            {
                m.insert("rarity".into(), Value::from(r));
            }
            if let Some(k) = card
                .and_then(|c| c.card_class.as_deref())
                .filter(|k| !k.is_empty())
            {
                m.insert("cardClass".into(), Value::from(k));
            }
            Value::Object(m)
        })
        .collect();
    let hero_class = def
        .heroes
        .first()
        .and_then(|dbf| look(*dbf))
        .and_then(|c| c.card_class.clone());
    let mut extra = vec![
        ("format", Value::from(def.format)),
        (
            "heroes",
            serde_json::to_value(&def.heroes).unwrap_or(Value::Null),
        ),
        ("cards", Value::Array(cards)),
        (
            "sideboards",
            serde_json::to_value(&def.sideboards).unwrap_or_else(|_| Value::Array(Vec::new())),
        ),
    ];
    if let Some(k) = hero_class {
        extra.push(("heroClass", Value::from(k)));
    }
    merge_ok(&extra)
}

/// `{ ...ipcOk(), ...extra }`：TS 的展开语法在 Rust 侧要手拼。
fn merge_ok(extra: &[(&str, Value)]) -> Value {
    let mut m = match reply::ok() {
        Value::Object(m) => m,
        _ => serde_json::Map::new(),
    };
    for (k, v) in extra {
        m.insert((*k).to_string(), v.clone());
    }
    Value::Object(m)
}
