//! 我方 / 对手卡组导入与卡组库 CRUD（TS `mainIpcHandlers.registerDeckIpc`）。
//!
//! 卡组码编解码走 `hm_core::deckstring`，卡组分析走 `hm_data::cards::analysis`；
//! 卡组库 CRUD 走 [`crate::stores::Stores::with_deck_lib`]（`hm_data::decklib::DeckLibrary`）。
//!
//! | 通道 | 实现 |
//! | --- | --- |
//! | `import-deck` / `import-opp-deck` | `hm_core::tracker::Tracker::{set_active_deck, import_opponent_deck}` |
//! | `clear-deck` / `clear-opp-deck` | 同上的 `clear_*` |
//! | `analyze-deck` | `hm_core::deckstring::decode` + `hm_data::cards::analysis::analyze_deck` |
//! | `encode-deck` / `decode-deck` | `hm_core::deckstring::{encode,decode}_deckstring` |
//! | `deck-lib-*` 五条 | `hm_data::decklib::DeckLibrary`（经 `Stores`） |
//! | `deck-lib-next` | [`switch_to_next_deck`]（与热键共用，定位规则 `policy::next_deck_code`） |
//!
//! # 卡库的取法
//!
//! `Stores::cards()` 是 `Arc<RwLock<CardsDb>>`（load / refresh 要 `&mut`），而
//! `hm_core::CardsDb::get` 返回 `&CardData`，借用活不过读守卫——所以按 dbfId 反查卡牌
//! 的两条（`analyze-deck` / `decode-deck`）取的是
//! [`crate::stores::Stores::cards_snapshot`] 给的**不可变快照 `Arc`**。

// 命令返回 `Result<Value, ()>`：失败一律走 `reply::*` 的形状，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use std::sync::Arc;

use hm_core::ipc::IpcResult;
use serde_json::Value;
use tauri::{AppHandle, Manager as _, State, Window};

use crate::context::AppContext;
use crate::guard;
use crate::ipc::{reply, validate};

/// 共享卡库的不可变快照（见模块头「卡库的取法」）。
///
/// 刷新 / 后台下载完成后 [`crate::stores::Stores`] 会整份换新，这里拿到的永远是
/// 调用那一刻的那一份，不会随后台写入而失效。
fn cards_db(ctx: &State<'_, AppContext>) -> Arc<hm_data::cards::CardsDb> {
    ctx.stores().cards_snapshot()
}

/// 卡组库导入时无名卡组的缺省名：**本地**时间 `YYYY-MM-DD HH:MM:SS`（A1-08）。
///
/// TS 用 `new Date().toLocaleString()`（本地时间）；移植时换成了 UTC ISO 串，UTC+8 用户看到的
/// 名字比本地时间少 8 h、格式也是机器口径。
#[must_use]
pub fn deck_default_name(now_ms: i64, tz: hm_data::clock::LocalTz) -> String {
    let t = hm_data::clock::civil_from_ms(now_ms, tz.offset_minutes(now_ms));
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// 通道 `import-deck`：手动导入我方卡组（悬浮层也可调，WP-G）。
#[tauri::command]
pub async fn import_deck(app: AppHandle, window: Window, text: Option<Value>) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        import_deck_blocking(app.clone(), window, app.state::<AppContext>(), text)
    })
    .await
}

fn import_deck_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    text: Option<Value>,
) -> Value {
    guard!(window, "import-deck");
    let code = validate::parse_deck_text(text.as_ref());

    let err = ctx.engine().import_deck(&code);
    if err.is_none() {
        crate::app::broadcast(&app);
    }
    reply::import_result(err.as_deref())
}

/// 通道 `clear-deck`：清掉手动卡组，回到自动识别。
#[tauri::command]
pub async fn clear_deck(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        clear_deck_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn clear_deck_blocking(app: AppHandle, window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "clear-deck");

    ctx.engine().clear_manual_deck();
    crate::app::broadcast(&app);
    // TS handler 无返回值（undefined），这里是 null——JSON 上等价
    Value::Null
}

/// 通道 `import-opp-deck`：手动导入对手卡组。
#[tauri::command]
pub async fn import_opp_deck(
    app: AppHandle,
    window: Window,
    text: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        import_opp_deck_blocking(app.clone(), window, app.state::<AppContext>(), text)
    })
    .await
}

fn import_opp_deck_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    text: Option<Value>,
) -> Value {
    guard!(window, "import-opp-deck");
    let code = validate::parse_deck_text(text.as_ref());

    let err = ctx.engine().import_opponent_deck(&code);
    if err.is_none() {
        crate::app::broadcast(&app);
    }
    reply::import_result(err.as_deref())
}

/// 通道 `clear-opp-deck`。
#[tauri::command]
pub async fn clear_opp_deck(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        clear_opp_deck_blocking(app.clone(), window, app.state::<AppContext>())
    })
    .await
}

fn clear_opp_deck_blocking(app: AppHandle, window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "clear-opp-deck");

    ctx.engine().clear_opponent_deck();
    crate::app::broadcast(&app);
    Value::Null
}

/// 通道 `deck-lib-list`：卡组库列表（只读，悬浮层也可调，WP-G）。
#[tauri::command]
pub async fn deck_lib_list(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        deck_lib_list_blocking(window, app.state::<AppContext>())
    })
    .await
}

fn deck_lib_list_blocking(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "deck-lib-list");
    let decks = ctx.stores().with_deck_lib(|lib| lib.list());
    serde_json::to_value(decks).unwrap_or_else(|_| Value::Array(Vec::new()))
}

/// 「下一套卡组」的结果（IR2-C-06：热键与 `deck-lib-next` 共用 [`switch_to_next_deck`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NextDeckOutcome {
    /// 已换上卡组库里的下一套（并已广播）。
    Switched,
    /// 卡组库为空。
    Empty,
    /// 库里每一套都与当前卡组同牌表（只存了这一套，或它的几份）：没有可换的。
    NoOther,
    /// 引擎拒绝导入（导入错误码；引擎未装配为 `unavailable`）。
    Failed(String),
}

/// 切到卡组库里的下一套——「下一套卡组」的**唯一**实现（IR2-C-06）：全局热键
///（`hotkeys::switch_to_next_deck`）与悬浮层工具条（`deck-lib-next`）都走这里，定位规则只在
/// [`crate::policy::next_deck_code`] 一处（同牌表多份跳过、不原地打转）。
///
/// 卡组码取自卡组库（锁外：`DeckLibrary` 的读会碰磁盘缓存）；「当前是哪套 → 换下一套」在同一次
/// 引擎持锁内（S5：不进 `Ctx`）。真的换了才广播。
pub(crate) fn switch_to_next_deck(app: &AppHandle, ctx: &AppContext) -> NextDeckOutcome {
    let codes: Vec<String> = ctx
        .stores()
        .with_deck_lib(|lib| lib.list().into_iter().map(|d| d.code).collect());
    if codes.is_empty() {
        return NextDeckOutcome::Empty;
    }
    let outcome = ctx
        .engine()
        .with(
            |e| match crate::policy::next_deck_code(&codes, e.deck_code().as_deref()) {
                None => NextDeckOutcome::NoOther,
                Some(code) => e
                    .import_deck(&code)
                    .map_or(NextDeckOutcome::Switched, NextDeckOutcome::Failed),
            },
        )
        .unwrap_or_else(|| NextDeckOutcome::Failed("unavailable".to_string()));
    if outcome == NextDeckOutcome::Switched {
        crate::app::broadcast(app);
    }
    outcome
}

/// 通道 `deck-lib-next`：悬浮层 / 独立面板工具条的「下一套卡组」（IR2-C-06）。
///
/// 与热键同走 [`switch_to_next_deck`]；此前工具条在渲染层自己定位（TS `nextDeckIndex`，先全表找
/// 文本相同、再找指纹相同），热键走 Rust（单遍取「文本或指纹相同」的首个），两份规则不同、同牌表
/// 多份时都会原地打转。回包是契约类型 `IpcResult`：换上 `{ ok: true, error: null }`；库为空
/// `empty`、库里只有与当前同牌表的卡组 `noOther`、导入失败为引擎的错误码、越权 `forbidden`。
#[tauri::command]
pub async fn deck_lib_next(app: AppHandle, window: Window) -> Result<IpcResult, ()> {
    crate::ipc::blocking_reply(app, move |app| deck_lib_next_blocking(&app, &window)).await
}

fn deck_lib_next_blocking(app: &AppHandle, window: &Window) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "deck-lib-next") {
        return denied;
    }
    let ctx = app.state::<AppContext>();
    match switch_to_next_deck(app, &ctx) {
        NextDeckOutcome::Switched => IpcResult::success(),
        NextDeckOutcome::Empty => IpcResult::failure("empty"),
        NextDeckOutcome::NoOther => IpcResult::failure("noOther"),
        NextDeckOutcome::Failed(code) => IpcResult::failure(&code),
    }
}

/// 通道 `analyze-deck`：解码卡组码后算曲线 / 类型 / 尘 / 符文；失败返回 `null`。
///
/// 口径同 TS：入参允许整段分享文本（`preferredDeckstring` 先抠码），解码失败一律 `null`
/// （不是错误壳——组卡器每敲一个字符都会调它）。
#[tauri::command]
pub async fn analyze_deck(
    app: AppHandle,
    window: Window,
    code: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        analyze_deck_blocking(window, app.state::<AppContext>(), code)
    })
    .await
}

fn analyze_deck_blocking(window: Window, ctx: State<'_, AppContext>, code: Option<Value>) -> Value {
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
    let db = cards_db(&ctx);
    let analysis = hm_data::cards::analysis::analyze_deck(&like, |dbf| db.get_by_dbf(dbf));
    serde_json::to_value(analysis).unwrap_or(Value::Null)
}

/// 通道 `deck-lib-save`：新增一条卡组库记录。
#[tauri::command]
pub async fn deck_lib_save(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        deck_lib_save_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

fn deck_lib_save_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> Value {
    guard!(window, "deck-lib-save");
    // 载荷不合法与「抽不出卡组码」同归 badcode（卡组码不容半份）
    let Some(parsed) = validate::parse_deck_lib_save(payload.as_ref()) else {
        return reply::bad_code();
    };
    let raw = parsed["code"].as_str().unwrap_or("");
    let Some(code) = hm_core::deckstring::extract_deckstring(raw) else {
        return reply::bad_code();
    };
    let stores = ctx.stores();
    // 职业由卡组码里的英雄反查；解不出就留空（卡组照存）
    let klass = hm_core::deckstring::decode_deckstring(&code)
        .ok()
        .and_then(|d| d.heroes.first().copied())
        .and_then(|dbf| {
            stores.with_cards(|db| db.get_by_dbf(dbf).and_then(|c| c.card_class.clone()))
        });
    let patch = hm_data::decklib::DeckPatch {
        name: Some(hm_data::decklib::deck_lib_display_name(
            parsed["name"].as_str(),
            &deck_default_name(crate::logging::now_ms(), hm_data::clock::LocalTz::System),
        )),
        code: Some(code),
        klass,
        tags: parsed["tags"].as_array().map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        }),
        notes: parsed["notes"].as_str().map(str::to_owned),
    };
    match stores.with_deck_lib(|lib| lib.save(&patch)) {
        Ok(_) => reply::ok(),
        Err(e) => reply::err(&decklib_error_code(&e)),
    }
}

/// `DeckLibraryError` → 面向渲染层的稳定错误码。
///
/// `deck-library-load-failed`（读失败拒写）必须原样回传，不能吞成泛化 `write`——
/// 它是唯一能让用户知道「本次会话不会写盘」的信号。
fn decklib_error_code(err: &hm_data::decklib::DeckLibraryError) -> String {
    match err {
        hm_data::decklib::DeckLibraryError::LoadFailed => "deck-library-load-failed".to_string(),
        hm_data::decklib::DeckLibraryError::LimitReached => "limit".to_string(),
        hm_data::decklib::DeckLibraryError::InvalidDeck => "invalid".to_string(),
        hm_data::decklib::DeckLibraryError::Fs(_) => "write".to_string(),
    }
}

/// 通道 `deck-lib-update`：按 id 局部更新。
#[tauri::command]
pub async fn deck_lib_update(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        deck_lib_update_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

fn deck_lib_update_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> Value {
    guard!(window, "deck-lib-update");
    let Some(parsed) = validate::parse_deck_lib_update(payload.as_ref()) else {
        return reply::not_found();
    };
    let id = parsed["id"].as_str().unwrap_or("").to_string();
    let p = &parsed["patch"];
    // 缺省 ≠ 空串：缺省是「不改」，空串是「改成空」
    let patch = hm_data::decklib::DeckPatch {
        name: p.get("name").and_then(Value::as_str).map(str::to_owned),
        code: p.get("code").and_then(Value::as_str).map(str::to_owned),
        klass: p.get("klass").and_then(Value::as_str).map(str::to_owned),
        tags: p.get("tags").and_then(Value::as_array).map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        }),
        notes: p.get("notes").and_then(Value::as_str).map(str::to_owned),
    };
    match ctx.stores().with_deck_lib(|lib| lib.update(&id, &patch)) {
        Ok(updated) => reply::ok_or_not_found(updated.is_some()),
        Err(e) => reply::err(&decklib_error_code(&e)),
    }
}

/// 通道 `deck-lib-delete`。
#[tauri::command]
pub async fn deck_lib_delete(
    app: AppHandle,
    window: Window,
    id: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        deck_lib_delete_blocking(window, app.state::<AppContext>(), id)
    })
    .await
}

fn deck_lib_delete_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    id: Option<Value>,
) -> Value {
    guard!(window, "deck-lib-delete");
    let id = validate::parse_card_id(id.as_ref());
    // 删不到也是 `{ ok:false, error:null }`（TS `ipcOkFlag`），与其它错误码不同构
    match ctx.stores().with_deck_lib(|lib| lib.remove(&id)) {
        Ok(removed) => reply::ok_flag(removed),
        Err(e) => reply::err(&decklib_error_code(&e)),
    }
}

/// 通道 `deck-lib-save-current`：把当前追踪到的卡组存进库。
#[tauri::command]
pub async fn deck_lib_save_current(app: AppHandle, window: Window) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        deck_lib_save_current_blocking(window, app.state::<AppContext>())
    })
    .await
}

fn deck_lib_save_current_blocking(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "deck-lib-save-current");
    // 当前没有卡组时 TS 回 ipcNoDeck。只取引擎锁、只算要用的两件 VM（S5 / C1-05：
    // 旧实现在 `Ctx` 锁内装整份 12 个 VM 的快照）
    let (raw_code, deck_name, my_class) = ctx
        .engine()
        .read(|e| {
            (
                e.deck_code(),
                e.deck_vm().map(|d| d.name),
                e.tracker().game_vm().my_class,
            )
        })
        .unwrap_or_default();
    let Some(raw_code) = raw_code.filter(|c| !c.is_empty()) else {
        return reply::no_deck();
    };
    // 与 deck-lib-save 不同：这里抽不出卡组码时**不拒**，回退整段 trim（TS preferredDeckstring）
    let code = hm_core::deckstring::extract_deckstring(&raw_code)
        .unwrap_or_else(|| raw_code.trim().to_string());
    let stores = ctx.stores();
    let klass = my_class.filter(|k| !k.is_empty()).or_else(|| {
        hm_core::deckstring::decode_deckstring(&code)
            .ok()
            .and_then(|d| d.heroes.first().copied())
            .and_then(|dbf| {
                stores.with_cards(|db| db.get_by_dbf(dbf).and_then(|c| c.card_class.clone()))
            })
    });
    let patch = hm_data::decklib::DeckPatch {
        name: Some(hm_data::decklib::deck_lib_display_name(
            deck_name.as_deref(),
            &deck_default_name(crate::logging::now_ms(), hm_data::clock::LocalTz::System),
        )),
        code: Some(code),
        klass,
        tags: None,
        notes: None,
    };
    match stores.with_deck_lib(|lib| lib.save(&patch)) {
        Ok(_) => reply::ok(),
        Err(e) => reply::err(&decklib_error_code(&e)),
    }
}

/// 通道 `encode-deck`：组卡器把草稿编成卡组码。
#[tauri::command]
pub async fn encode_deck(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        encode_deck_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

fn encode_deck_blocking(
    window: Window,
    _ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> Value {
    guard!(window, "encode-deck");
    let Some(parsed) = validate::parse_encode_deck(payload.as_ref()) else {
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
pub async fn decode_deck(app: AppHandle, window: Window, text: Option<Value>) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        decode_deck_blocking(window, app.state::<AppContext>(), text)
    })
    .await
}

fn decode_deck_blocking(window: Window, ctx: State<'_, AppContext>, text: Option<Value>) -> Value {
    guard!(window, "decode-deck");
    let text = validate::parse_deck_text(text.as_ref());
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
    let look = |dbf: i64| db.get_by_dbf(dbf);
    let attached = attached_owner_costs(&def, ctx.stores().arena_deck_model(), &db);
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
            // NEW-core-data-04：Zilliax 一类取模块费用之和（与卡组页 / 悬浮层的卡组 VM 同口径）
            let cost = attached
                .get(dbf_id)
                .copied()
                .unwrap_or_else(|| card.map_or(0, |c| c.cost));
            m.insert("cost".into(), Value::from(cost));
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

/// 卡组码里「模块是主人一部分」类主人（Zilliax 一类，[`hm_core::rules::deck_model::SideboardKind::Attached`]）
/// 的真实费用：主人 dbfId → 模块费用之和（NEW-core-data-04）。
///
/// 卡组页 / 悬浮层的卡组 VM 一直按模块之和给费用、按它排序；组卡器载入卡组码取卡库原费用（本体 0 费），
/// 同一套牌 Zilliax 在组卡器排第一格、在卡组页排在模块和的位置。求和口径与卡组 VM 共用
/// [`hm_core::rules::deck_model::attached_owner_cost`]；没带模块（和为 0）的主人不进表，回落卡库费用。
fn attached_owner_costs(
    def: &hm_core::deckstring::DeckDefinition,
    model: &hm_core::rules::deck_model::DeckModelTables,
    db: &hm_data::cards::CardsDb,
) -> std::collections::HashMap<i64, i64> {
    use hm_core::rules::deck_model::{attached_owner_cost, SideboardKind};
    let mut owners: Vec<i64> = def.sideboards.iter().map(|sb| sb.owner).collect();
    owners.sort_unstable();
    owners.dedup();
    owners
        .into_iter()
        .filter(|&owner| {
            let owner_id = db.get_by_dbf(owner).map(|c| c.id.as_str());
            model.sideboard_kind(owner_id, owner) == Some(SideboardKind::Attached)
        })
        .filter_map(|owner| {
            let parts = def
                .sideboards
                .iter()
                .filter(|sb| sb.owner == owner)
                .map(|sb| (sb.card, sb.count));
            attached_owner_cost(parts, |dbf| db.get_by_dbf(dbf).map(|c| c.cost))
                .map(|cost| (owner, cost))
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use super::decklib_error_code;
    use crate::stores::test_stores;
    use hm_data::decklib::{DeckLibraryError, DeckPatch};

    /// A1-08：无名卡组的缺省名是本地时间（UTC+8 下 2026-09-23 01:23:45Z = 本地 09:23:45）。
    #[test]
    fn deck_default_name_uses_local_time() {
        // 2026-09-23T01:23:45.678Z
        let now = 1_790_126_625_678;
        assert_eq!(
            super::deck_default_name(now, hm_data::clock::LocalTz::Fixed(480)),
            "2026-09-23 09:23:45"
        );
        assert_eq!(
            super::deck_default_name(now, hm_data::clock::LocalTz::Fixed(-300)),
            "2026-09-22 20:23:45"
        );
    }

    /// 五条卡组库命令的业务面：新增 → 列表 → 局部更新 → 删除。
    #[test]
    fn deck_library_crud_round_trip() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        let saved = s
            .with_deck_lib(|lib| {
                lib.save(&DeckPatch {
                    name: Some("测试卡组".to_string()),
                    code: Some("AAECAQcGkAI=".to_string()),
                    klass: Some("MAGE".to_string()),
                    tags: Some(vec!["天梯".to_string()]),
                    notes: Some("备注".to_string()),
                })
            })
            .expect("保存");
        assert_eq!(saved.name, "测试卡组");
        assert_eq!(s.with_deck_lib(|lib| lib.len()), 1);

        // patch 里只出现的键才改：这里只改名字，tags / notes 必须原样保留
        let updated = s
            .with_deck_lib(|lib| {
                lib.update(
                    &saved.id,
                    &DeckPatch {
                        name: Some("改名了".to_string()),
                        ..DeckPatch::default()
                    },
                )
            })
            .expect("更新")
            .expect("命中");
        assert_eq!(updated.name, "改名了");
        assert_eq!(updated.tags, vec!["天梯".to_string()]);
        assert_eq!(updated.notes, "备注");
        assert_eq!(updated.created_at, saved.created_at, "createdAt 不可改");

        // id 不存在 → Ok(None) → 命令回 notfound
        assert!(s
            .with_deck_lib(|lib| lib.update("no-such-id", &DeckPatch::default()))
            .expect("更新")
            .is_none());

        assert!(s.with_deck_lib(|lib| lib.remove(&saved.id)).expect("删除"));
        assert!(
            !s.with_deck_lib(|lib| lib.remove(&saved.id)).expect("删除"),
            "删不到时命令回 ok:false / error:null"
        );
        assert_eq!(s.with_deck_lib(|lib| lib.len()), 0);
    }

    /// 落盘后重开：WAL 能把记录读回来（卡组库的增量写）。
    #[test]
    fn deck_library_survives_reopen() {
        let dir = tempfile::tempdir().expect("临时目录");
        {
            let s = test_stores(dir.path());
            s.with_deck_lib(|lib| {
                lib.save(&DeckPatch {
                    name: Some("持久".to_string()),
                    code: Some("AAECAQcGkAI=".to_string()),
                    ..DeckPatch::default()
                })
            })
            .expect("保存");
        }
        let again = test_stores(dir.path());
        let decks = again.with_deck_lib(|lib| lib.list());
        assert_eq!(decks.len(), 1);
        assert_eq!(decks[0].name, "持久");
    }

    /// 读失败拒写的语义码必须原样回传，不能吞成泛化 `write`。
    #[test]
    fn load_failed_code_is_passed_through() {
        assert_eq!(
            decklib_error_code(&DeckLibraryError::LoadFailed),
            "deck-library-load-failed"
        );
        assert_eq!(decklib_error_code(&DeckLibraryError::LimitReached), "limit");
        assert_eq!(
            decklib_error_code(&DeckLibraryError::InvalidDeck),
            "invalid"
        );
    }

    /// NEW-core-data-04：组卡器载入卡组码时，Zilliax 一类（备牌区是主人的组成部分，随包 deckModel.json
    /// 里 `TOY_330` = attached）的费用取模块之和，与卡组页 / 悬浮层的卡组 VM 同口径；普通卡、没带模块的
    /// Zilliax 不进表（回落卡库费用）。修前 decode-deck 一律回卡库原费用（本体 0 费），同一套牌 Zilliax
    /// 在组卡器排第一格、在卡组页排在模块和的位置。
    #[test]
    fn decode_deck_costs_attached_owner_as_module_sum() {
        use hm_core::deckstring::{DeckDefinition, SideboardCard};
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        crate::stores::test_load_cards(
            &stores,
            &serde_json::json!([
                { "id": "TOY_330", "dbfId": 102983, "name": "奇利亚斯豪华版3000型", "cost": 0, "rarity": "LEGENDARY" },
                { "id": "TOY_330t5", "dbfId": 900101, "name": "模块甲", "cost": 2 },
                { "id": "TOY_330t9", "dbfId": 900102, "name": "模块乙", "cost": 3 },
                { "id": "TOY_330t12", "dbfId": 900103, "name": "外观", "cost": 0 },
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4 },
                { "id": "ETC_080", "dbfId": 90749, "name": "乐队经理", "cost": 3 },
                { "id": "SB_DRUM", "dbfId": 900001, "name": "鼓手", "cost": 2 }
            ]),
        );
        let def = DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(102983, 1), (315, 2), (90749, 1)],
            sideboards: vec![
                SideboardCard {
                    card: 900101,
                    owner: 102983,
                    count: 1,
                },
                SideboardCard {
                    card: 900102,
                    owner: 102983,
                    count: 1,
                },
                SideboardCard {
                    card: 900103,
                    owner: 102983,
                    count: 1,
                },
                SideboardCard {
                    card: 900001,
                    owner: 90749,
                    count: 1,
                },
            ],
        };
        let db = stores.cards_snapshot();
        let costs = super::attached_owner_costs(&def, stores.arena_deck_model(), &db);
        assert_eq!(costs.get(&102983), Some(&5), "模块 2 + 3，外观 0 不计");
        assert_eq!(
            costs.len(),
            1,
            "只有 attached 类进表：E.T.C.（separate）与普通卡回落卡库费用：{costs:?}"
        );
        let bare = DeckDefinition {
            sideboards: Vec::new(),
            ..def
        };
        assert!(
            super::attached_owner_costs(&bare, stores.arena_deck_model(), &db).is_empty(),
            "没带模块的 Zilliax 回落卡库费用（与卡组 VM 同：和为 0 不覆盖）"
        );
    }
}
