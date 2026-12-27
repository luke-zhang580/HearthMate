//! 我方 / 对手卡组导入与卡组库 CRUD。
//!
//! 卡组码编解码走 `hm_core::deckstring`，卡组分析走 `hm_data::cards::analysis`；
//! 卡组库 CRUD 走 [`crate::stores::Stores::with_deck_lib`]（`hm_data::decklib::DeckLibrary`）；存 / 改 / 删走
//! [`crate::stores::Stores::with_deck_lib_mut`]（卡组库提交后发布轻量读面，帧查询不等待 WAL / fsync），
//! 成功后推一帧。
//!
//! | 通道 | 实现 |
//! | --- | --- |
//! | `import-deck` / `import-opp-deck` | `hm_core::tracker::Tracker::{set_active_deck, import_opponent_deck}` |
//! | `clear-deck` / `clear-opp-deck` | 同上的 `clear_*` |
//! | `analyze-deck` | `hm_core::deckstring::decode_deckstring` + `hm_data::cards::analysis::analyze_deck` |
//! | `encode-deck` / `decode-deck` | `hm_core::deckstring::{encode,decode}_deckstring` |
//! | `deck-lib-*` 五条 | `hm_data::decklib::DeckLibrary`（经 `Stores`） |
//! | `deck-lib-next` | `crate::deck_switch::switch_to_next_deck`（服务层，与热键共用，定位规则 `policy::next_deck_code`） |
//!
//! # 回包
//!
//! 全部命令回契约类型（`hm_contract::ipc`），不再手拼 `Value`；线上字节与原手拼相同（本模块用例对拍）：
//!
//! | 通道 | 回包 |
//! | --- | --- |
//! | `import-deck` / `import-opp-deck` / `deck-lib-save` / `deck-lib-update` / `deck-lib-delete` / `deck-lib-save-current` / `deck-lib-next` | `IpcResult` |
//! | `clear-deck` / `clear-opp-deck` | `IpcReply<()>`（`null`） |
//! | `deck-lib-list` | `IpcReply<Vec<SavedDeck>>`（裸数组） |
//! | `analyze-deck` | `IpcReply<Option<DeckAnalysis>>`（解码失败 `null`） |
//! | `encode-deck` / `decode-deck` | `EncodeDeckReply` / `DecodeDeckReply`（`{ ok, error, … }`） |
//!
//! # 卡库的取法
//!
//! 工作库在 `CardsService` 的 `Mutex` 里（加载者串行写，宿主不持这把锁），而
//! `hm_core::CardsDb::get` 返回 `&CardData`，借用活不过锁守卫——所以按 dbfId 反查卡牌
//! 的两条（`analyze-deck` / `decode-deck`）取的是
//! [`crate::stores::Stores::cards_snapshot`] 给的**不可变快照 `Arc`**。

// 命令返回 `Result<回包, ()>`：失败一律走回包里的 `{ ok: false, error }`，`Err` 只在阻塞体 panic 时出现。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use std::sync::Arc;

use hm_contract::ipc::{
    DeckSideboardCard, DecodeDeckReply, DecodedDeckCard, EncodeDeckReply, IpcErrorCode, IpcReply,
    IpcResult,
};
use hm_contract::types::{DeckAnalysis, SavedDeck};
use hm_domain::ipc_validate as validate;
use serde_json::Value;
use tauri::{AppHandle, Manager as _, State, Window};

use crate::context::AppContext;
use crate::deck_switch::{switch_to_next_deck, NextDeckOutcome};

/// 共享卡库的不可变快照（见模块头「卡库的取法」）。
///
/// 刷新 / 后台下载完成后 [`crate::stores::Stores`] 会整份换新，这里拿到的永远是
/// 调用那一刻的那一份，不会随后台写入而失效。
fn cards_db(ctx: &State<'_, AppContext>) -> Arc<hm_data::cards::CardsDb> {
    ctx.stores().cards_snapshot()
}

/// 卡组库导入时无名卡组的缺省名：**本地**时间 `YYYY-MM-DD HH:MM:SS`。
///
/// 不用 UTC ISO 串：UTC+8 用户看到的名字会比本地时间少 8 h、格式也是机器口径。
#[must_use]
pub fn deck_default_name(now_ms: i64, tz: hm_data::clock::LocalTz) -> String {
    let t = hm_data::clock::civil_from_ms(now_ms, tz.offset_minutes(now_ms));
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// 导入类命令的回包（原 `reply::import_result`）：引擎没回错误码即
/// `{ ok: true, error: null }`，否则 `{ ok: false, error: <码> }`。
/// `import-deck` / `import-opp-deck` / `import-opp-from-match` 共用。
#[must_use]
pub(crate) fn import_reply(err: Option<IpcErrorCode>) -> IpcResult {
    match err {
        Some(code) => IpcResult::failure(code),
        None => IpcResult::success(),
    }
}

/// 通道 `import-deck`：手动导入我方卡组（悬浮层也可调）。
#[tauri::command]
pub async fn import_deck(
    app: AppHandle,
    window: Window,
    text: Option<Value>,
) -> Result<IpcResult, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "import-deck") {
        return Ok(denied);
    }
    let code = validate::parse_deck_text(text.as_ref());
    let ctx = app.state::<AppContext>();
    let err = ctx.engine().import_deck_async(code, false).await;
    if err.is_none() {
        crate::bus::broadcast(&app);
    }
    Ok(import_reply(err))
}

/// 通道 `clear-deck`：清掉手动卡组，回到自动识别。
#[tauri::command]
pub async fn clear_deck(app: AppHandle, window: Window) -> Result<IpcReply<()>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "clear-deck") {
        return Ok(IpcReply::Failed(denied));
    }
    let ctx = app.state::<AppContext>();
    ctx.engine().clear_deck_async(false).await;
    crate::bus::broadcast(&app);
    Ok(IpcReply::Data(()))
}

/// 通道 `import-opp-deck`：手动导入对手卡组。
#[tauri::command]
pub async fn import_opp_deck(
    app: AppHandle,
    window: Window,
    text: Option<Value>,
) -> Result<IpcResult, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "import-opp-deck") {
        return Ok(denied);
    }
    let code = validate::parse_deck_text(text.as_ref());
    let ctx = app.state::<AppContext>();
    let err = ctx.engine().import_deck_async(code, true).await;
    if err.is_none() {
        crate::bus::broadcast(&app);
    }
    Ok(import_reply(err))
}

/// 通道 `clear-opp-deck`。
#[tauri::command]
pub async fn clear_opp_deck(app: AppHandle, window: Window) -> Result<IpcReply<()>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "clear-opp-deck") {
        return Ok(IpcReply::Failed(denied));
    }
    let ctx = app.state::<AppContext>();
    ctx.engine().clear_deck_async(true).await;
    crate::bus::broadcast(&app);
    Ok(IpcReply::Data(()))
}

/// 通道 `deck-lib-list`：卡组库列表（只读，悬浮层也可调；**裸数组**，越权时是 `forbidden` 信封）。
#[tauri::command]
pub async fn deck_lib_list(app: AppHandle, window: Window) -> Result<IpcReply<Vec<SavedDeck>>, ()> {
    crate::ipc::blocking(app, move |app| {
        deck_lib_list_blocking(window, app.state::<AppContext>())
    })
    .await
}

fn deck_lib_list_blocking(window: Window, ctx: State<'_, AppContext>) -> IpcReply<Vec<SavedDeck>> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "deck-lib-list") {
        return IpcReply::Failed(denied);
    }
    IpcReply::Data(ctx.stores().with_deck_lib(|lib| lib.list()))
}

/// 通道 `deck-lib-next`：悬浮层 / 独立面板工具条的「下一套卡组」。
///
/// 与热键同走 `crate::deck_switch::switch_to_next_deck`（服务层），「下一套卡组」只有这一份定位规则。
/// 回包是契约类型 `IpcResult`：
/// 换上 `{ ok: true, error: null }`；库为空 `empty`、库里只有与当前同牌表的卡组 `noOther`、导入失败为
/// 引擎的错误码、越权 `forbidden`。
#[tauri::command]
pub async fn deck_lib_next(app: AppHandle, window: Window) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| deck_lib_next_blocking(&app, &window)).await
}

fn deck_lib_next_blocking(app: &AppHandle, window: &Window) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "deck-lib-next") {
        return denied;
    }
    let ctx = app.state::<AppContext>();
    match switch_to_next_deck(app, &ctx) {
        NextDeckOutcome::Switched => IpcResult::success(),
        NextDeckOutcome::Empty => IpcResult::failure(IpcErrorCode::Empty),
        NextDeckOutcome::NoOther => IpcResult::failure(IpcErrorCode::NoOther),
        NextDeckOutcome::Failed(code) => IpcResult::failure(code),
    }
}

/// 通道 `analyze-deck`：解码卡组码后算曲线 / 类型 / 尘 / 符文；失败返回 `null`。
///
/// 入参允许整段分享文本（`preferredDeckstring` 先抠码），解码失败一律 `null`
/// （不是错误壳——组卡器每敲一个字符都会调它）。
#[tauri::command]
pub async fn analyze_deck(
    app: AppHandle,
    window: Window,
    code: Option<Value>,
) -> Result<IpcReply<Option<DeckAnalysis>>, ()> {
    crate::ipc::blocking(app, move |app| {
        analyze_deck_blocking(window, app.state::<AppContext>(), code)
    })
    .await
}

fn analyze_deck_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    code: Option<Value>,
) -> IpcReply<Option<DeckAnalysis>> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "analyze-deck") {
        return IpcReply::Failed(denied);
    }
    let raw = validate::parse_deck_text(code.as_ref());
    IpcReply::Data(deck_analysis_of(&raw, &cards_db(&ctx)))
}

/// `analyze-deck` 的业务体（与命令分开，便于用真卡库测线上形状）：抠码、解码、分析；抠不出 / 解不开
/// 为 `None`（线上 `null`）。
#[must_use]
pub(crate) fn deck_analysis_of(raw: &str, db: &hm_data::cards::CardsDb) -> Option<DeckAnalysis> {
    let extracted = hm_core::deckstring::preferred_deckstring(raw);
    if extracted.trim().is_empty() {
        return None;
    }
    let def = hm_core::deckstring::decode_deckstring(&extracted).ok()?;
    let like = hm_data::cards::analysis::DeckDefinitionLike {
        cards: def.cards.clone(),
        sideboards: def.sideboards.iter().map(|s| (s.card, s.count)).collect(),
    };
    Some(hm_data::cards::analysis::analyze_deck(&like, |dbf| {
        db.get_by_dbf(dbf)
    }))
}

/// 通道 `deck-lib-save`：新增一条卡组库记录。
#[tauri::command]
pub async fn deck_lib_save(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        let reply = deck_lib_save_blocking(window, app.state::<AppContext>(), payload);
        broadcast_on_lib_change(&app, &reply);
        reply
    })
    .await
}

/// 卡组库改动成功后推一帧：`DeckVM.libDeckId`（悬浮层切换卡组弹层的「当前那套」）随库变，局外没有别的
/// 帧时也要及时到达。存 / 改 / 删 / 存当前四条通道共用；失败（含越权、删不到）不推。
fn broadcast_on_lib_change(app: &AppHandle, reply: &IpcResult) {
    if reply.ok {
        crate::bus::broadcast(app);
    }
}

fn deck_lib_save_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "deck-lib-save") {
        return denied;
    }
    // 载荷不合法与「抽不出卡组码」同归 badCode（卡组码不容半份）
    let Some(parsed) = validate::parse_deck_lib_save(payload.as_ref()) else {
        return IpcResult::failure(IpcErrorCode::BadCode);
    };
    let Some(code) = hm_core::deckstring::extract_deckstring(&parsed.code) else {
        return IpcResult::failure(IpcErrorCode::BadCode);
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
            Some(parsed.name.as_str()),
            &deck_default_name(
                hm_data::clock::system_now_ms(),
                hm_data::clock::LocalTz::System,
            ),
        )),
        code: Some(code),
        klass,
        tags: Some(parsed.tags),
        notes: Some(parsed.notes),
    };
    match stores.with_deck_lib_mut(|lib| lib.save(&patch)) {
        Ok(_) => IpcResult::success(),
        Err(e) => decklib_failure(&e),
    }
}

/// 卡组库写失败的信封：`{ ok: false, error: <decklib_error_code> }`。
fn decklib_failure(err: &hm_data::decklib::DeckLibraryError) -> IpcResult {
    let reply = IpcResult::failure(decklib_error_code(err));
    // 写盘失败 / 启动读失败拒写带短因（[`IpcResult::reason`]），删除失败的 toast 拼进句子；错误码不变
    match err {
        hm_data::decklib::DeckLibraryError::LoadFailed => {
            reply.with_reason(hm_contract::presentation::UiText::key("err.kind.readOnly"))
        }
        hm_data::decklib::DeckLibraryError::Fs(e) => {
            reply.with_reason(hm_domain::status_page::err_toast_text(&e.host_error()))
        }
        _ => reply,
    }
}

/// `DeckLibraryError` → 面向渲染层的稳定错误码。
///
/// `deckLibraryLoadFailed`（读失败拒写）必须原样回传，不能吞成泛化 `write`——
/// 它是唯一能让用户知道「本次会话不会写盘」的信号。
fn decklib_error_code(err: &hm_data::decklib::DeckLibraryError) -> IpcErrorCode {
    match err {
        hm_data::decklib::DeckLibraryError::LoadFailed => IpcErrorCode::DeckLibraryLoadFailed,
        hm_data::decklib::DeckLibraryError::LimitReached => IpcErrorCode::Limit,
        hm_data::decklib::DeckLibraryError::InvalidDeck => IpcErrorCode::Invalid,
        hm_data::decklib::DeckLibraryError::Fs(_) => IpcErrorCode::Write,
    }
}

/// 通道 `deck-lib-update`：按 id 局部更新。
#[tauri::command]
pub async fn deck_lib_update(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        let reply = deck_lib_update_blocking(window, app.state::<AppContext>(), payload);
        broadcast_on_lib_change(&app, &reply);
        reply
    })
    .await
}

fn deck_lib_update_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "deck-lib-update") {
        return denied;
    }
    let Some(parsed) = validate::parse_deck_lib_update(payload.as_ref()) else {
        return IpcResult::failure(IpcErrorCode::NotFound);
    };
    let patch = hm_data::decklib::DeckPatch {
        name: parsed.name,
        code: parsed.code,
        klass: parsed.klass,
        tags: parsed.tags,
        notes: parsed.notes,
    };
    match ctx
        .stores()
        .with_deck_lib_mut(|lib| lib.update(&parsed.id, &patch))
    {
        Ok(Some(_)) => IpcResult::success(),
        Ok(None) => IpcResult::failure(IpcErrorCode::NotFound),
        Err(e) => decklib_failure(&e),
    }
}

/// 通道 `deck-lib-delete`。
#[tauri::command]
pub async fn deck_lib_delete(
    app: AppHandle,
    window: Window,
    id: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        let reply = deck_lib_delete_blocking(window, app.state::<AppContext>(), id);
        broadcast_on_lib_change(&app, &reply);
        reply
    })
    .await
}

fn deck_lib_delete_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    id: Option<Value>,
) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "deck-lib-delete") {
        return denied;
    }
    let id = validate::parse_card_id(id.as_ref());
    // 删不到也是 `{ ok:false, error:null }`，与其它错误码不同构
    match ctx.stores().with_deck_lib_mut(|lib| lib.remove(&id)) {
        Ok(removed) => IpcResult::flag(removed),
        Err(e) => decklib_failure(&e),
    }
}

/// 通道 `deck-lib-save-current`：把当前追踪到的卡组存进库。
#[tauri::command]
pub async fn deck_lib_save_current(app: AppHandle, window: Window) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        let reply = deck_lib_save_current_blocking(window, app.state::<AppContext>());
        broadcast_on_lib_change(&app, &reply);
        reply
    })
    .await
}

fn deck_lib_save_current_blocking(window: Window, ctx: State<'_, AppContext>) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "deck-lib-save-current") {
        return denied;
    }
    // 当前没有卡组时回 `IpcErrorCode::NoDeck`。短持 FrameHub 发布槽读锁克隆已发布快照，再取 deck / game 字段
    // （旧实现在 `Ctx` 锁内装整份 12 个 VM 的快照）
    let snapshot = ctx.engine().snapshot();
    let raw_code = snapshot
        .snapshot
        .deck
        .as_ref()
        .and_then(|deck| deck.code.clone());
    let deck_name = snapshot
        .snapshot
        .deck
        .as_ref()
        .map(|deck| deck.name.clone());
    let my_class = snapshot.snapshot.game.my_class.clone();
    let Some(raw_code) = raw_code.filter(|c| !c.is_empty()) else {
        return IpcResult::failure(IpcErrorCode::NoDeck);
    };
    // 与 deck-lib-save 不同：这里抽不出卡组码时**不拒**，回退整段 trim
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
            &deck_default_name(
                hm_data::clock::system_now_ms(),
                hm_data::clock::LocalTz::System,
            ),
        )),
        code: Some(code),
        klass,
        tags: None,
        notes: None,
    };
    match stores.with_deck_lib_mut(|lib| lib.save(&patch)) {
        Ok(_) => IpcResult::success(),
        Err(e) => decklib_failure(&e),
    }
}

/// 通道 `encode-deck`：组卡器把草稿编成卡组码。
#[tauri::command]
pub async fn encode_deck(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<EncodeDeckReply, ()> {
    crate::ipc::blocking(app, move |_app| {
        encode_deck_blocking(&window, payload.as_ref())
    })
    .await
}

fn encode_deck_blocking(window: &Window, payload: Option<&Value>) -> EncodeDeckReply {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "encode-deck") {
        return denied.into();
    }
    encode_reply(payload)
}

/// `encode-deck` 的业务体（入参校验 + 编码；与命令分开，便于测线上形状）：成功 `{ ok: true, error: null, code }`，
/// 载荷不合法 `badData`，编码失败 `error`。
#[must_use]
pub(crate) fn encode_reply(payload: Option<&Value>) -> EncodeDeckReply {
    let Some(def) = validate::parse_encode_deck(payload) else {
        return EncodeDeckReply::failed(IpcErrorCode::BadData);
    };
    match hm_core::deckstring::encode_deckstring(&def) {
        // 编码失败绝不回传原始 message：deckstring 的错误文本不是 kebab 码，
        // 一律回 `error`
        Err(e) => {
            tracing::warn!("[ipc] encode-deck 失败：{e}");
            EncodeDeckReply::failed(IpcErrorCode::Error)
        }
        Ok(code) => EncodeDeckReply::encoded(code),
    }
}

/// 通道 `decode-deck`：组卡器载入已有卡组码。
///
/// **卡牌明细在这里解析**：渲染层只有 dbfId，没有按 dbfId 反查卡库的通道，
/// 让它为一份 30 张的卡组再发 30 次 IPC 不合算。卡库没就绪时 `card` 字段为空，
/// 渲染层照常按 dbfId 建草稿行（只是显示不出名字与费用）。
#[tauri::command]
pub async fn decode_deck(
    app: AppHandle,
    window: Window,
    text: Option<Value>,
) -> Result<DecodeDeckReply, ()> {
    crate::ipc::blocking(app, move |app| {
        decode_deck_blocking(window, app.state::<AppContext>(), text)
    })
    .await
}

fn decode_deck_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    text: Option<Value>,
) -> DecodeDeckReply {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "decode-deck") {
        return denied.into();
    }
    let text = validate::parse_deck_text(text.as_ref());
    decode_reply(&text, &cards_db(&ctx), ctx.stores().arena_deck_model())
}

/// `decode-deck` 的业务体（与命令分开，便于用真卡库测线上形状）。
///
/// 成功 `{ ok: true, error: null, format, heroes, cards, sideboards, heroClass? }`（键序同原 `{ ...ipcOk(), … }`
/// 手拼）；抠不出卡组码 `badData`，解码失败 `error`（不回传原始 message）。
#[must_use]
pub(crate) fn decode_reply(
    text: &str,
    db: &hm_data::cards::CardsDb,
    model: &hm_core::rules::deck_model::DeckModelTables,
) -> DecodeDeckReply {
    // 允许粘贴整段分享文本：extract_deckstring 先把卡组码抠出来，再解码
    let Some(extracted) = hm_core::deckstring::extract_deckstring(text) else {
        return DecodeDeckReply::failed(IpcErrorCode::BadData);
    };
    let def = match hm_core::deckstring::decode_deckstring(&extracted) {
        Ok(d) => d,
        Err(e) => {
            tracing::warn!("[ipc] decode-deck 失败：{e}");
            return DecodeDeckReply::failed(IpcErrorCode::Error);
        }
    };
    let attached = attached_owner_costs(&def, model, db);
    // 卡库没就绪时明细留空（空串 / 0），渲染层照常按 dbfId 建草稿行
    let row = |dbf_id: i64, count: i64| {
        let card = db.get_by_dbf(dbf_id);
        DecodedDeckCard {
            construction: db.construction_of(dbf_id),
            card_type: card.and_then(|c| c.card_type.clone()),
            rune_cost: card.map(|c| {
                let r = c.rune_cost.unwrap_or_default();
                hm_contract::types::DeckRunes {
                    blood: r.blood,
                    frost: r.frost,
                    unholy: r.unholy,
                }
            }),
            deck_eligible: card.map(|c| c.is_deck_eligible()),
            standard_legal: card.and_then(|c| db.standard_legality(c.set.as_deref())),
            dbf_id,
            count,
            card_id: card.map_or_else(String::new, |c| c.id.clone()),
            name: card.map_or_else(String::new, |c| c.name.clone()),
            // Zilliax 一类取模块费用之和（与卡组页 / 悬浮层的卡组 VM 同口径）
            cost: attached
                .get(&dbf_id)
                .copied()
                .unwrap_or_else(|| card.map_or(0, |c| c.cost)),
            rarity: card
                .and_then(|c| c.rarity.clone())
                .filter(|r| !r.is_empty()),
            card_class: card
                .and_then(|c| c.card_class.clone())
                .filter(|k| !k.is_empty()),
            // 多职业牌的全部职业（组卡器判职业冲突用），空列表视同缺省
            classes: card
                .and_then(|c| c.classes.clone())
                .filter(|v| !v.is_empty()),
        }
    };
    let cards: Vec<DecodedDeckCard> = def
        .cards
        .iter()
        .map(|&(id, count)| row(id, count))
        .collect();
    let mut sideboard_ids: Vec<i64> = def.sideboards.iter().map(|s| s.card).collect();
    sideboard_ids.sort_unstable();
    sideboard_ids.dedup();
    let sideboard_cards = sideboard_ids.into_iter().map(|id| row(id, 1)).collect();
    let hero_class = def
        .heroes
        .first()
        .and_then(|&dbf| db.get_by_dbf(dbf))
        .and_then(|c| c.card_class.clone());
    let sideboards: Vec<DeckSideboardCard> = def
        .sideboards
        .iter()
        .map(|s| DeckSideboardCard {
            card: s.card,
            owner: s.owner,
            count: s.count,
        })
        .collect();
    DecodeDeckReply {
        ok: true,
        error: None,
        format: Some(def.format),
        heroes: Some(def.heroes),
        cards: Some(cards),
        sideboards: Some(sideboards),
        sideboard_cards: Some(sideboard_cards),
        hero_class,
    }
}

/// 卡组码里「模块是主人一部分」类主人（Zilliax 一类，[`hm_core::rules::deck_model::SideboardKind::Attached`]）
/// 的真实费用：主人 dbfId → 模块费用之和。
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

/// 通道 `copy-overlay-deck`：悬浮层 / 独立面板一键复制我方或对手当前卡组码，
/// 并更新剪贴板轮询去重账本，防止刚复制出的卡组码触发外部导入提示。
#[tauri::command]
pub async fn copy_overlay_deck(
    app: AppHandle,
    window: Window,
    side: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        copy_overlay_deck_blocking(app, window, side)
    })
    .await
}

fn copy_overlay_deck_blocking(app: AppHandle, window: Window, side: Option<Value>) -> IpcResult {
    use tauri_plugin_clipboard_manager::ClipboardExt as _;
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "copy-overlay-deck") {
        return denied;
    }
    let Some(side_str) = side.as_ref().and_then(Value::as_str) else {
        return IpcResult::failure(IpcErrorCode::Invalid);
    };
    let ctx = app.state::<AppContext>();
    let stores = ctx.stores();
    let frame = crate::engine_host::EngineFrameInput::collect(ctx.engine());
    let format = match frame.snapshot.game.format_type.as_deref() {
        Some("FT_WILD") => 1,
        Some("FT_CLASSIC") => 3,
        Some("FT_TWIST") => 4,
        _ => 2,
    };
    let is_arena = hm_contract::game_type::is_arena_type(frame.snapshot.game.game_type.as_deref());
    let code = match side_str {
        "mine" => {
            if let Some(existing) = ctx.engine().deck_code().filter(|s| !s.is_empty()) {
                Some(existing)
            } else if let Some(d) = frame.snapshot.deck.as_ref() {
                if let Some(existing) = d.code.clone().filter(|s| !s.is_empty()) {
                    Some(existing)
                } else {
                    encode_side_deck_full(
                        &stores,
                        format,
                        frame.snapshot.game.my_class.as_deref(),
                        is_arena,
                        false,
                        d.cards
                            .iter()
                            .map(|c| (c.card_id.as_str(), c.initial.max(c.remaining).max(1))),
                        &d.sideboards,
                    )
                }
            } else {
                None
            }
        }
        "opp" => {
            let opp = &frame.snapshot.opp;
            if opp.deck_imported && !opp.deck.is_empty() {
                encode_side_deck_full(
                    &stores,
                    format,
                    opp.klass.as_deref(),
                    is_arena,
                    false,
                    opp.deck
                        .iter()
                        .map(|c| (c.card_id.as_str(), c.initial.max(c.remaining).max(1))),
                    &[],
                )
            } else {
                let mut merged: indexmap::IndexMap<&str, i64> = indexmap::IndexMap::new();
                for c in &opp.deck {
                    let entry = merged.entry(c.card_id.as_str()).or_insert(0);
                    *entry = (*entry).max(c.initial.max(c.remaining).max(1));
                }
                let mut known_counts: indexmap::IndexMap<&str, i64> = indexmap::IndexMap::new();
                for c in &opp.deck_known {
                    if !c.card_id.is_empty() {
                        *known_counts.entry(c.card_id.as_str()).or_insert(0) += 1;
                    }
                }
                for (cid, cnt) in known_counts {
                    let entry = merged.entry(cid).or_insert(0);
                    *entry = (*entry).max(cnt);
                }
                for c in &opp.played {
                    let entry = merged.entry(c.card_id.as_str()).or_insert(0);
                    *entry = (*entry).max(c.count);
                }
                encode_side_deck_full(
                    &stores,
                    format,
                    opp.klass.as_deref(),
                    is_arena,
                    true,
                    merged.into_iter(),
                    &[],
                )
            }
        }
        _ => return IpcResult::failure(IpcErrorCode::Invalid),
    };
    let Some(code) = code.filter(|c| !c.is_empty()) else {
        return IpcResult::failure(IpcErrorCode::NoDeck);
    };
    if let Err(err) = app.clipboard().write_text(&code) {
        tracing::warn!("[ipc] copy-overlay-deck 写入剪贴板失败：{err}");
        return IpcResult::failure(IpcErrorCode::Write);
    }
    ctx.with(|c| {
        c.last_clipboard_text.clone_from(&code);
        c.last_announced_deck = code;
    });
    IpcResult::success()
}

#[cfg(test)]
pub(crate) fn encode_side_deck<'a>(
    stores: &crate::stores::Stores,
    format: i64,
    hero_class: Option<&str>,
    entries: impl Iterator<Item = (&'a str, i64)>,
) -> Option<String> {
    encode_side_deck_full(stores, format, hero_class, false, true, entries, &[])
}

fn card_matches_class_or_tourist(
    card: &hm_core::cards_db::CardData,
    want_class: &str,
    tourist_classes: &[String],
) -> bool {
    if want_class.is_empty() {
        return true;
    }
    let classes: Vec<&str> = card
        .classes
        .iter()
        .flatten()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    let have: Vec<&str> = if classes.is_empty() {
        card.card_class
            .as_deref()
            .filter(|s| !s.is_empty())
            .into_iter()
            .collect()
    } else {
        classes
    };
    if have.is_empty() {
        return true;
    }
    have.iter().any(|k| {
        let up = k.to_ascii_uppercase();
        up == want_class
            || up == hm_contract::deck_rules::NEUTRAL_CLASS
            || (card.set.as_deref() == Some("ISLAND_VACATION") && tourist_classes.contains(&up))
    })
}

pub(crate) fn encode_side_deck_full<'a>(
    stores: &crate::stores::Stores,
    format: i64,
    hero_class: Option<&str>,
    is_arena: bool,
    sanitize_opp: bool,
    entries: impl Iterator<Item = (&'a str, i64)>,
    sideboards: &[hm_contract::types::SideboardGroupVM],
) -> Option<String> {
    let raw_entries: Vec<(&str, i64)> = entries.collect();
    if raw_entries.is_empty() {
        return None;
    }
    let want_class = hero_class
        .map(|s| s.trim().to_ascii_uppercase())
        .unwrap_or_default();
    let (hero, cards, sb_cards) = stores.with_cards(|db| {
        let hero =
            hm_core::deckstring::hero_dbf_for_class(hero_class, |id| db.get(id).map(|c| c.dbf_id));
        let lookup_card = |id: &str| {
            db.get(id)
                .filter(|c| c.is_constructed_card())
                .or_else(|| db.get_by_alias(id))
        };
        let mut tourist_classes: Vec<String> = Vec::new();
        if sanitize_opp && !is_arena && !want_class.is_empty() {
            for &(cid, count) in &raw_entries {
                if count <= 0 || hm_core::card_id::is_the_coin(cid) {
                    continue;
                }
                if let Some(card) = lookup_card(cid).filter(|c| c.is_constructed_card()) {
                    if card_matches_class_or_tourist(card, &want_class, &[]) {
                        for m in card.mechanics.iter().flatten() {
                            if let Some(tc) = m.strip_suffix("_TOURIST") {
                                let up = tc.to_ascii_uppercase();
                                if !tourist_classes.contains(&up) {
                                    tourist_classes.push(up);
                                }
                            }
                        }
                    }
                }
            }
        }

        let mut merged_dbf: indexmap::IndexMap<i64, (i64, bool)> = indexmap::IndexMap::new();
        let mut has_renathal = false;
        for &(cid, raw_count) in &raw_entries {
            if raw_count <= 0 || hm_core::card_id::is_the_coin(cid) {
                continue;
            }
            let Some(card) = lookup_card(cid) else {
                continue;
            };
            if card.dbf_id <= 0 || !card.is_constructed_card() {
                continue;
            }
            if sanitize_opp
                && sideboards.is_empty()
                && card.dbf_id == hm_contract::deck_rules::ZILLIAX_DBF
            {
                continue;
            }
            if sanitize_opp
                && !is_arena
                && !card_matches_class_or_tourist(card, &want_class, &tourist_classes)
            {
                continue;
            }
            if hm_core::card_id::strip_set_prefix(&card.id) == "REV_018" {
                has_renathal = true;
            }
            let is_legendary = card
                .rule_rarity()
                .is_some_and(|r| r.eq_ignore_ascii_case("LEGENDARY"));
            let entry = merged_dbf.entry(card.dbf_id).or_insert((0, is_legendary));
            entry.0 = entry.0.max(raw_count);
            entry.1 |= is_legendary;
        }

        let max_total = if sanitize_opp {
            if is_arena {
                30
            } else if has_renathal {
                hm_contract::deck_rules::DECK_MAX_SIZE
            } else {
                hm_contract::deck_rules::DECK_STANDARD_SIZE
            }
        } else {
            60
        };
        let mut cards = Vec::new();
        let mut total = 0_i64;
        for (dbf, (raw_count, is_legendary)) in merged_dbf {
            let cap = if is_arena || (!sanitize_opp && raw_count > 2) {
                hm_contract::deck_rules::ENCODE_MAX_COPIES
            } else if is_legendary {
                1
            } else {
                2
            };
            let allowed = raw_count.clamp(1, cap).min(max_total.saturating_sub(total));
            if allowed <= 0 {
                break;
            }
            cards.push((dbf, allowed));
            total += allowed;
            if total >= max_total {
                break;
            }
        }

        let mut sb_cards = Vec::new();
        for g in sideboards {
            let Some(owner_dbf) = lookup_card(&g.owner_card_id)
                .or_else(|| db.get_by_alias(&g.owner_card_id))
                .map(|c| c.dbf_id)
                .filter(|&d| d > 0 && cards.iter().any(|&(cid, _)| cid == d))
            else {
                continue;
            };
            for sc in &g.cards {
                let Some(sc_card) = db.get(&sc.card_id).or_else(|| db.get_by_alias(&sc.card_id))
                else {
                    continue;
                };
                if sc_card.dbf_id <= 0 {
                    continue;
                }
                if owner_dbf == hm_contract::deck_rules::ZILLIAX_DBF
                    || sc_card.is_constructed_card()
                {
                    sb_cards.push(hm_core::deckstring::SideboardCard {
                        card: sc_card.dbf_id,
                        owner: owner_dbf,
                        count: sc.initial.max(sc.remaining).clamp(1, 2),
                    });
                }
            }
        }

        (hero, cards, sb_cards)
    });
    let hero = hero?;
    if cards.is_empty() {
        return None;
    }
    hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
        format,
        heroes: vec![hero],
        cards,
        sideboards: sb_cards,
    })
    .ok()
}

#[cfg(test)]
mod tests {
    use super::decklib_error_code;
    use crate::stores::{test_load_cards, test_stores};
    use hm_contract::ipc::{IpcErrorCode, IpcReply};
    use hm_contract::types::{DeckAnalysis, SavedDeck};
    use hm_data::decklib::{DeckLibraryError, DeckPatch};
    use serde_json::{json, Value};

    fn wire<T: serde::Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }

    fn keys(v: &Value) -> Vec<&str> {
        v.as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect()
    }

    /// 火球术（法师，FREE）、稀有度 / 职业为空串的一张、基础法师英雄。
    fn cards_fixture() -> Value {
        json!([
            { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "type": "SPELL",
              "rarity": "FREE", "cardClass": "MAGE", "set": "CORE", "collectible": true },
            { "id": "TST_001", "dbfId": 316, "name": "空白", "cost": 1, "type": "SPELL",
              "rarity": "", "cardClass": "", "set": "CORE", "collectible": true },
            { "id": "HERO_08", "dbfId": 637, "name": "吉安娜·普罗德摩尔", "cost": 0,
              "type": "HERO", "cardClass": "MAGE", "set": "HERO_SKINS", "collectible": true }
        ])
    }

    /// 法师英雄 + 两张火球术 + 一张空白 + 一张卡库里没有的牌。
    fn fixture_code() -> String {
        hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(315, 2), (316, 1), (99_999, 1)],
            sideboards: Vec::new(),
        })
        .expect("编码")
    }

    /// 导入 / 卡组库写入类命令回 `IpcResult`：与原 `reply::import_result` / `ok` / `err` / `ok_flag` 同字节。
    #[test]
    fn import_and_library_replies_keep_the_envelope_bytes() {
        assert_eq!(
            wire(&super::import_reply(None)),
            r#"{"ok":true,"error":null}"#
        );
        assert_eq!(
            wire(&super::import_reply(Some(IpcErrorCode::Invalid))),
            r#"{"ok":false,"error":"invalid"}"#
        );
        // 错误码不变，末尾追加短因（读失败拒写 → `err.kind.readOnly`）
        assert_eq!(
            wire(&super::decklib_failure(&DeckLibraryError::LoadFailed)),
            r#"{"ok":false,"error":"deckLibraryLoadFailed","reason":{"key":"err.kind.readOnly"}}"#
        );
        // 限额 / 坏卡组是业务码，渲染层各有专句，不带短因
        assert_eq!(
            wire(&super::decklib_failure(&DeckLibraryError::LimitReached)),
            r#"{"ok":false,"error":"limit"}"#
        );
        // 删不到：`{ ok: false, error: null }`
        assert_eq!(
            wire(&hm_contract::ipc::IpcResult::flag(false)),
            r#"{"ok":false,"error":null}"#
        );
    }

    /// `deck-lib-list`：`IpcReply<Vec<SavedDeck>>` 写出的字节与原 `serde_json::to_value(decks)` 相同，读回不变。
    #[test]
    fn deck_lib_list_reply_is_the_bare_array() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        s.with_deck_lib_mut(|lib| {
            lib.save(&DeckPatch {
                name: Some("甲".to_string()),
                code: Some("AAECAQcGkAI=".to_string()),
                klass: Some("MAGE".to_string()),
                tags: Some(vec!["天梯".to_string()]),
                notes: None,
            })
        })
        .expect("保存");
        let decks = s.with_deck_lib(|lib| lib.list());
        let legacy = wire(&serde_json::to_value(&decks).expect("旧拼法"));
        let reply: IpcReply<Vec<SavedDeck>> = IpcReply::Data(decks);
        assert_eq!(wire(&reply), legacy);
        assert!(legacy.starts_with("[{"), "裸数组：{legacy}");
        let back: IpcReply<Vec<SavedDeck>> = serde_json::from_str(&legacy).expect("读回");
        assert_eq!(back, reply);
    }

    /// `analyze-deck`：解不开 / 空入参是 `null`，解得开就是 `DeckAnalysis` 本体（与原 `to_value(analysis)` 同字节）。
    #[test]
    fn analyze_deck_reply_is_the_analysis_or_null() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(&s, &cards_fixture());
        let db = s.cards_snapshot();
        for raw in ["", "   ", "不是卡组码"] {
            let none: IpcReply<Option<DeckAnalysis>> =
                IpcReply::Data(super::deck_analysis_of(raw, &db));
            assert_eq!(wire(&none), "null", "{raw:?}");
        }
        let analysis = super::deck_analysis_of(&fixture_code(), &db).expect("解得开");
        let legacy = wire(&serde_json::to_value(&analysis).expect("旧拼法"));
        let reply = IpcReply::Data(Some(analysis));
        assert_eq!(wire(&reply), legacy);
        let back: IpcReply<Option<DeckAnalysis>> = serde_json::from_str(&legacy).expect("读回");
        assert_eq!(back, reply);
    }

    /// `encode-deck`：成功 `{ ok: true, error: null, code }`（原 `{ ...ipcOk(), code }` 的键序），载荷不合法 `badData`。
    #[test]
    fn encode_deck_reply_matches_the_hand_built_shape() {
        let ok = super::encode_reply(Some(&json!({
            "format": 2,
            "heroes": [637],
            "cards": [[315, 2], [316, 1]],
        })));
        let v = serde_json::to_value(&ok).expect("序列化");
        assert_eq!(keys(&v), ["ok", "error", "code"]);
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["error"], Value::Null, "error 恒写出 null");
        let code = v["code"].as_str().expect("code");
        let decoded = hm_core::deckstring::decode_deckstring(code).expect("编出来的码解得开");
        assert_eq!(decoded.heroes, vec![637]);
        let back: hm_contract::ipc::EncodeDeckReply = serde_json::from_value(v).expect("读回");
        assert_eq!(back, ok);
        for bad in [json!(null), json!("x"), json!({ "format": 2 })] {
            assert_eq!(
                wire(&super::encode_reply(Some(&bad))),
                r#"{"ok":false,"error":"badData"}"#,
                "{bad}"
            );
        }
    }

    /// `encode-deck` 按入参逐条锁住线上字节：`format` 只认不小于 1 的有限数、截断取整（`2.7` 编成 2；`0.5`
    /// 回 `badData`）；英雄 / 牌 / 备牌的数值只认正整数（`637.0` 这类整值浮点照收），牌行多出的元素不看；
    /// 任一条不合法（含 `sideboards: null`）整条回 `badData`。
    #[test]
    fn encode_deck_reply_bytes_follow_the_payload_rules() {
        use hm_core::deckstring::{encode_deckstring, DeckDefinition, SideboardCard};
        let encoded = |format, sideboards| {
            let code = encode_deckstring(&DeckDefinition {
                format,
                heroes: vec![637],
                cards: vec![(315, 2), (316, 1)],
                sideboards,
            })
            .expect("编码");
            format!(r#"{{"ok":true,"error":null,"code":"{code}"}}"#)
        };
        let reply = |payload: Value| wire(&super::encode_reply(Some(&payload)));
        let with_sideboard = json!({ "format": 2, "heroes": [637], "cards": [[315, 2], [316, 1]],
            "sideboards": [{ "card": 315, "owner": 316, "count": 2 }] });
        let sideboard = SideboardCard {
            card: 315,
            owner: 316,
            count: 2,
        };
        assert_eq!(reply(with_sideboard), encoded(2, vec![sideboard]));
        assert_eq!(
            reply(json!({ "format": 2.7, "heroes": [637.0], "cards": [[315, 2.0, 9], [316, 1]] })),
            encoded(2, Vec::new())
        );
        for bad in [
            json!({ "format": "2", "heroes": [637], "cards": [] }),
            json!({ "format": -1, "heroes": [637], "cards": [] }),
            json!({ "format": 0.5, "heroes": [637], "cards": [[315, 2], [316, 1]] }),
            json!({ "format": 2, "heroes": [637, 0], "cards": [] }),
            json!({ "format": 2, "heroes": [637], "cards": [[315, 2], [316]] }),
            json!({ "format": 2, "heroes": [637], "cards": [[315, 2], [316, 41]] }),
            json!({ "format": 2, "heroes": [637], "cards": [[315, 2]], "sideboards": null }),
            json!({ "format": 2, "heroes": [637], "cards": [[315, 2]], "sideboards": [
                { "card": 315, "owner": 316, "count": 2 }, { "card": 315, "owner": 316 }
            ] }),
        ] {
            assert_eq!(
                reply(bad.clone()),
                r#"{"ok":false,"error":"badData"}"#,
                "{bad}"
            );
        }
    }

    #[test]
    fn builder_sideboards_round_trip_through_host_validation_and_codec() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let db = stores.cards_snapshot();
        for format in [1, 2, 4] {
            for sideboards in [
                json!([]),
                json!([{ "card": 315, "owner": 316, "count": 2 }]),
            ] {
                let payload = json!({ "format": format, "heroes": [637],
                    "cards": [[315, 2], [316, 1]], "sideboards": sideboards });
                let encoded = super::encode_reply(Some(&payload));
                assert!(encoded.ok);
                let decoded = super::decode_reply(
                    encoded.code.as_deref().unwrap(),
                    &db,
                    stores.arena_deck_model(),
                );
                assert!(decoded.ok);
                assert_eq!(decoded.format, Some(format));
                assert_eq!(decoded.heroes, Some(vec![637]));
                assert_eq!(
                    serde_json::to_value(decoded.sideboards.unwrap()).unwrap(),
                    sideboards
                );
                let mut cards: Vec<_> = decoded
                    .cards
                    .unwrap()
                    .iter()
                    .map(|c| (c.dbf_id, c.count))
                    .collect();
                cards.sort_unstable();
                assert_eq!(cards, [(315, 2), (316, 1)]);
            }
        }
    }

    /// `decode-deck`：成功形状逐键、逐字段与原手拼相同（键序 `ok, error, format, heroes, cards, sideboards, heroClass`；
    /// 牌行 `dbfId, count, cardId, name, cost, rarity?, cardClass?`，卡库查不到时空串 / 0、稀有度与职业为空时缺省）。
    #[test]
    fn decode_deck_reply_matches_the_hand_built_shape() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(&s, &cards_fixture());
        let db = s.cards_snapshot();
        let reply = super::decode_reply(
            &format!("### 分享\n{}\n", fixture_code()),
            &db,
            s.arena_deck_model(),
        );
        let v = serde_json::to_value(&reply).expect("序列化");
        assert_eq!(
            keys(&v),
            [
                "ok",
                "error",
                "format",
                "heroes",
                "cards",
                "sideboards",
                "sideboardCards",
                "heroClass"
            ]
        );
        assert_eq!(v["ok"], json!(true));
        assert_eq!(v["error"], Value::Null);
        assert_eq!(v["format"], json!(2));
        assert_eq!(v["heroes"], json!([637]));
        assert_eq!(v["sideboards"], json!([]), "没有备牌区时是空数组");
        assert_eq!(v["heroClass"], json!("MAGE"));
        let cards = v["cards"].as_array().expect("cards");
        assert_eq!(cards.len(), 3);
        let row = |dbf: i64| {
            cards
                .iter()
                .find(|c| c["dbfId"] == json!(dbf))
                .unwrap_or_else(|| panic!("缺 {dbf}：{v}"))
        };
        assert_eq!(
            wire(row(315)),
            r#"{"construction":{"copyOfCardIds":[68208,68326,69501]},"type":"SPELL","runeCost":{"blood":0,"frost":0,"unholy":0},"deckEligible":true,"dbfId":315,"count":2,"cardId":"CS2_029","name":"火球术","cost":4,"rarity":"FREE","cardClass":"MAGE"}"#
        );
        assert_eq!(
            wire(row(316)),
            r#"{"type":"SPELL","runeCost":{"blood":0,"frost":0,"unholy":0},"deckEligible":true,"dbfId":316,"count":1,"cardId":"TST_001","name":"空白","cost":1}"#,
            "稀有度 / 职业为空串时不写"
        );
        assert_eq!(
            wire(row(99_999)),
            r#"{"dbfId":99999,"count":1,"cardId":"","name":"","cost":0}"#,
            "卡库查不到：空串 / 0"
        );
        let back: hm_contract::ipc::DecodeDeckReply = serde_json::from_value(v).expect("读回");
        assert_eq!(back, reply);
        let hero_code =
            hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
                format: 1,
                heroes: vec![637],
                cards: vec![(637, 1)],
                sideboards: Vec::new(),
            })
            .expect("结构可编码");
        let hero_reply = super::decode_reply(&hero_code, &db, s.arena_deck_model());
        assert_eq!(
            hero_reply.cards.expect("卡牌")[0].deck_eligible,
            Some(false),
            "可收藏初始英雄仍不能作为主牌"
        );
        assert_eq!(
            wire(&super::decode_reply(
                "不是卡组码",
                &db,
                s.arena_deck_model()
            )),
            r#"{"ok":false,"error":"badData"}"#
        );
    }

    /// 解码行带上多职业牌的全部职业（`classes` 追加在牌行末尾，单职业牌缺省、线上字节
    /// 不变）；载入卡组码后组卡器规则按它判职业冲突。
    #[test]
    fn decode_deck_rows_carry_multi_class_for_the_builder_rules() {
        use hm_contract::deck_rules::{draft_from_decoded, draft_problems, DraftProblem};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "TST_DUAL", "dbfId": 900, "name": "错配化石", "cost": 2, "type": "SPELL",
                  "rarity": "COMMON", "cardClass": "HUNTER", "classes": ["DEATHKNIGHT", "HUNTER"],
                  "set": "CORE", "collectible": true, "runeCost": { "blood": 2 } },
                { "id": "TST_EMPTY", "dbfId": 901, "name": "空列表", "cost": 1, "type": "SPELL",
                  "rarity": "COMMON", "cardClass": "ROGUE", "classes": [],
                  "set": "CORE", "collectible": true },
                { "id": "HERO_08", "dbfId": 637, "name": "吉安娜·普罗德摩尔", "cost": 0,
                  "type": "HERO", "cardClass": "MAGE", "set": "CORE", "collectible": true }
            ]),
        );
        let code = hm_core::deckstring::encode_deckstring(&hm_core::deckstring::DeckDefinition {
            format: 2,
            heroes: vec![637],
            cards: vec![(900, 2), (901, 1)],
            sideboards: Vec::new(),
        })
        .expect("编码");
        let db = s.cards_snapshot();
        let reply = super::decode_reply(&code, &db, s.arena_deck_model());
        let cards = reply.cards.clone().expect("cards");
        let row = |dbf: i64| {
            cards
                .iter()
                .find(|c| c.dbf_id == dbf)
                .unwrap_or_else(|| panic!("缺 {dbf}"))
        };
        assert_eq!(
            wire(row(900)),
            r#"{"type":"SPELL","runeCost":{"blood":2,"frost":0,"unholy":0},"deckEligible":true,"dbfId":900,"count":2,"cardId":"TST_DUAL","name":"错配化石","cost":2,"rarity":"COMMON","cardClass":"HUNTER","classes":["DEATHKNIGHT","HUNTER"]}"#
        );
        assert_eq!(row(901).classes, None, "空列表视同缺省");
        let draft = draft_from_decoded(&[row(900).clone()], |a, b| a.cmp(b));
        assert_eq!(draft[0].rune_cost.as_ref().map(|r| r.blood), Some(2));
        assert_eq!(draft[0].deck_eligible, Some(true));
        assert!(
            !draft_problems(&draft, "DEATHKNIGHT").contains(&DraftProblem::ClassConflict),
            "{:?}",
            draft_problems(&draft, "DEATHKNIGHT")
        );
        assert!(draft_problems(&draft, "MAGE").contains(&DraftProblem::ClassConflict));
    }

    /// 无名卡组的缺省名是本地时间（UTC+8 下 2026-09-23 01:23:45Z = 本地 09:23:45）。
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
            .with_deck_lib_mut(|lib| {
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
            .with_deck_lib_mut(|lib| {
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

        // id 不存在 → Ok(None) → 命令回 notFound
        assert!(s
            .with_deck_lib_mut(|lib| lib.update("no-such-id", &DeckPatch::default()))
            .expect("更新")
            .is_none());

        assert!(s
            .with_deck_lib_mut(|lib| lib.remove(&saved.id))
            .expect("删除"));
        assert!(
            !s.with_deck_lib_mut(|lib| lib.remove(&saved.id))
                .expect("删除"),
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
            s.with_deck_lib_mut(|lib| {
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
            decklib_error_code(&DeckLibraryError::LoadFailed).as_str(),
            "deckLibraryLoadFailed"
        );
        assert_eq!(
            decklib_error_code(&DeckLibraryError::LimitReached).as_str(),
            "limit"
        );
        assert_eq!(
            decklib_error_code(&DeckLibraryError::InvalidDeck).as_str(),
            "invalid"
        );
    }

    /// 组卡器载入卡组码时，Zilliax 一类（备牌区是主人的组成部分，随包 deckModel.json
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

    #[test]
    fn encode_side_deck_builds_valid_deckstring_from_overlay_cards() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        test_load_cards(&stores, &cards_fixture());
        let code = super::encode_side_deck(&stores, 2, Some("MAGE"), [("CS2_029", 2)].into_iter())
            .expect("编码成功");
        let decoded = hm_core::deckstring::decode_deckstring(&code).expect("可解码");
        assert_eq!(decoded.heroes, vec![637]);
        assert_eq!(decoded.cards, vec![(315, 2)]);
    }

    #[test]
    fn encode_side_deck_full_sanitizes_opponent_and_preserves_arena_and_sideboards() {
        use hm_contract::types::{CardVM, SideboardGroupVM};
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        test_load_cards(
            &stores,
            &json!([
                { "id": "HERO_08", "dbfId": 637, "name": "吉安娜", "cost": 0, "type": "HERO", "cardClass": "MAGE", "set": "HERO_SKINS", "collectible": true },
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "type": "SPELL", "rarity": "FREE", "cardClass": "MAGE", "set": "CORE", "collectible": true },
                { "id": "GAME_005", "dbfId": 1746, "name": "幸运币", "cost": 0, "type": "SPELL", "set": "CORE", "collectible": false },
                { "id": "TOK_001t", "dbfId": 99001, "name": "衍生镜像", "cost": 1, "type": "MINION", "cardClass": "MAGE", "set": "CORE", "collectible": false },
                { "id": "CS2_004", "dbfId": 613, "name": "真言术：盾", "cost": 1, "type": "SPELL", "rarity": "FREE", "cardClass": "PRIEST", "set": "CORE", "collectible": true },
                { "id": "LEG_MAGE", "dbfId": 88001, "name": "西芙", "cost": 6, "type": "MINION", "rarity": "LEGENDARY", "cardClass": "MAGE", "set": "TITANS", "collectible": true },
                { "id": "VAC_TOUR", "dbfId": 88002, "name": "圣骑游客", "cost": 4, "type": "MINION", "rarity": "LEGENDARY", "cardClass": "MAGE", "mechanics": ["PALADIN_TOURIST"], "set": "ISLAND_VACATION", "collectible": true },
                { "id": "VAC_PAL", "dbfId": 88003, "name": "沙滩圣契", "cost": 2, "type": "SPELL", "rarity": "COMMON", "cardClass": "PALADIN", "set": "ISLAND_VACATION", "collectible": true },
                { "id": "TOY_330", "dbfId": 102983, "name": "奇利亚斯", "cost": 0, "type": "MINION", "rarity": "LEGENDARY", "cardClass": "NEUTRAL", "set": "WHIZBANGS_WORKSHOP", "collectible": true },
                { "id": "ETC_080", "dbfId": 90749, "name": "乐队经理精英牛头人酋长", "cost": 4, "type": "MINION", "rarity": "LEGENDARY", "cardClass": "NEUTRAL", "set": "ETC", "collectible": true },
                { "id": "SB_CARD", "dbfId": 90750, "name": "蒸汽清洁器", "cost": 5, "type": "MINION", "rarity": "RARE", "cardClass": "NEUTRAL", "set": "ETC", "collectible": true }
            ]),
        );

        // 1. 构筑对手侧：剔除幸运币、衍生牌、无模块奇利亚斯与跨职业生成牌，保留游客合法牌，传说牌严格钳为 1 张
        let opp_code = super::encode_side_deck_full(
            &stores,
            2,
            Some("MAGE"),
            false,
            true,
            [
                ("GAME_005", 1),
                ("TOK_001t", 2),
                ("CS2_004", 2),
                ("TOY_330", 1),
                ("CS2_029", 3),
                ("LEG_MAGE", 2),
                ("VAC_TOUR", 1),
                ("VAC_PAL", 2),
            ]
            .into_iter(),
            &[],
        )
        .expect("对手卡组编码成功");
        let opp_dec = hm_core::deckstring::decode_deckstring(&opp_code).expect("解码");
        let opp_map: std::collections::BTreeMap<i64, i64> = opp_dec.cards.into_iter().collect();
        assert_eq!(opp_map.get(&315), Some(&2), "构筑普通牌最多 2 张");
        assert_eq!(opp_map.get(&88001), Some(&1), "构筑传说牌最多 1 张");
        assert_eq!(opp_map.get(&88002), Some(&1), "游客本体保留");
        assert_eq!(opp_map.get(&88003), Some(&2), "胜地历险记游客跨职业牌保留");
        assert!(!opp_map.contains_key(&1746), "幸运币必须剔除");
        assert!(!opp_map.contains_key(&99001), "不可收藏衍生牌必须剔除");
        assert!(!opp_map.contains_key(&613), "非游客跨职业生成牌必须剔除");
        assert!(!opp_map.contains_key(&102983), "无模块奇利亚斯必须剔除");

        // 2. 竞技场模式：保留 3 张及以上同名牌与多张传说
        let arena_code = super::encode_side_deck_full(
            &stores,
            2,
            Some("MAGE"),
            true,
            false,
            [("CS2_029", 4), ("LEG_MAGE", 2)].into_iter(),
            &[],
        )
        .expect("竞技场卡组编码成功");
        let arena_dec = hm_core::deckstring::decode_deckstring(&arena_code).expect("解码");
        let arena_map: std::collections::BTreeMap<i64, i64> = arena_dec.cards.into_iter().collect();
        assert_eq!(arena_map.get(&315), Some(&4), "竞技场保留 4 张火球术");
        assert_eq!(arena_map.get(&88001), Some(&2), "竞技场保留 2 张同名传说");

        // 3. 我方无码回退：完整保留 E.T.C. 备牌区
        let sb = vec![SideboardGroupVM {
            owner_card_id: "ETC_080".into(),
            owner_name: "乐队经理".into(),
            cards: vec![CardVM {
                card_id: "SB_CARD".into(),
                name: "蒸汽清洁器".into(),
                cost: 5,
                initial: 1,
                remaining: 1,
                ..CardVM::default()
            }],
        }];
        let mine_code = super::encode_side_deck_full(
            &stores,
            2,
            Some("MAGE"),
            false,
            false,
            [("CS2_029", 2), ("ETC_080", 1)].into_iter(),
            &sb,
        )
        .expect("我方回退编码成功");
        let mine_dec = hm_core::deckstring::decode_deckstring(&mine_code).expect("解码");
        assert_eq!(mine_dec.sideboards.len(), 1);
        assert_eq!(mine_dec.sideboards[0].owner, 90749);
        assert_eq!(mine_dec.sideboards[0].card, 90750);
    }
}
