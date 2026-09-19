//! 我方 / 对手卡组导入与卡组库 CRUD（TS `mainIpcHandlers.registerDeckIpc`）。
//!
//! **包边界**：卡组库五条（`deck-lib-list` / `save` / `update` / `delete` / `save-current`）
//! 归 W2-data（存储是 `hm_data::decklib::DeckLibrary`）；其余（`import-deck` /
//! `clear-deck` / `import-opp-deck` / `clear-opp-deck` / `analyze-deck` / `encode-deck` /
//! `decode-deck`）归 W2-engine，调用点仍带 `// W2-engine:` 注释。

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
    // W2-engine: hm_core::tracker::Tracker::import_deck（占位实现恒回 unavailable）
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
    // W2-engine: hm_core::tracker::Tracker::clear_manual_deck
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
    // W2-engine: hm_core::tracker::Tracker::import_opponent_deck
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
    // W2-engine: hm_core::tracker::Tracker::clear_opponent_deck
    ctx.with(|c| c.tracker.clear_opponent_deck());
    crate::app::broadcast(&app);
    Value::Null
}

/// 通道 `deck-lib-list`：卡组库列表（只读，悬浮层也可调，WP-G）。
#[tauri::command]
pub fn deck_lib_list(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "deck-lib-list");
    let decks = ctx.stores().with_deck_lib(|lib| lib.list());
    serde_json::to_value(decks).unwrap_or_else(|_| Value::Array(Vec::new()))
}

/// 通道 `analyze-deck`：解码卡组码后算曲线 / 类型 / 尘 / 符文；失败返回 `null`。
#[tauri::command]
pub fn analyze_deck(window: Window, _ctx: State<'_, AppContext>, code: Option<Value>) -> Value {
    guard!(window, "analyze-deck");
    let _code = validate::parse_deck_text(code.as_ref());
    // W2-engine: hm_data::cards::analysis + hm_core::deckstring
    Value::Null
}

/// 通道 `deck-lib-save`：新增一条卡组库记录。
#[tauri::command]
pub fn deck_lib_save(window: Window, ctx: State<'_, AppContext>, payload: Option<Value>) -> Value {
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
            &crate::logging::iso_ms(crate::logging::now_ms()),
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
pub fn deck_lib_update(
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
pub fn deck_lib_delete(window: Window, ctx: State<'_, AppContext>, id: Option<Value>) -> Value {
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
pub fn deck_lib_save_current(window: Window, ctx: State<'_, AppContext>) -> Value {
    guard!(window, "deck-lib-save-current");
    // 当前没有卡组时 TS 回 ipcNoDeck（W2-engine 接真 Tracker 前恒走这一支）
    let (raw_code, deck_name, my_class) = ctx.with(|c| {
        let snapshot = c.tracker.state_snapshot();
        (
            c.tracker.deck_code(),
            snapshot.deck.as_ref().map(|d| d.name.clone()),
            snapshot.game.my_class.clone(),
        )
    });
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
            &crate::logging::iso_ms(crate::logging::now_ms()),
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
pub fn encode_deck(window: Window, _ctx: State<'_, AppContext>, deck: Option<Value>) -> Value {
    guard!(window, "encode-deck");
    let Some(_parsed) = validate::parse_encode_deck(deck.as_ref()) else {
        return reply::invalid();
    };
    // W2-engine: hm_core::deckstring::encode_deckstring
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
    // W2-engine: hm_core::deckstring::decode_deckstring → { format, heroes, cards }
    reply::bad_code()
}

#[cfg(test)]
mod tests {
    use super::decklib_error_code;
    use crate::stores::test_stores;
    use hm_data::decklib::{DeckLibraryError, DeckPatch};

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
}
