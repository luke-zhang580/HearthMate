//! 卡库相关命令（TS `mainIpcHandlers.registerCardIpc`）。
//!
//! 卡库本体是 [`crate::stores::Stores::cards`]（`hm_data::cards::CardsDb`）。
//! 走网的两条（`refresh-cards` 的下载、`get-card-details` 的官网品质图）都在
//! `spawn_blocking` 里跑——`HttpClient` 是阻塞接口，占着 tokio 工作线程会把 IPC 卡住。

// Tauri 的**异步**命令一旦带上 `State<'_, _>` 这样的生命周期参数，返回类型就必须是
// `Result<_, E>`（否则 `#[tauri::command]` 展开时借用活不过 future）。我们这几条命令
// 从不返回 `Err`——失败一律走 `reply::*` 的 `{ok:false,error}` 形状，与同步命令一致。
// 因此这里的 `Result<Value, ()>` 是纯粹的类型学噪声，显式豁免。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use std::sync::Mutex;

use hm_core::ipc::{DeckStatsReply, IpcReply};
use serde_json::{Map, Value};
use tauri::{AppHandle, Manager as _, State, Window};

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

/// 通道 `refresh-cards`：重新拉取 / 重建卡库。**无返回值**（TS handler 也不返回）。
///
/// 副作用顺序与 TS 一致：
/// 1. `refresh_related` 是 fire-and-forget（官网卡牌库 API，慢且可失败，完成后自己广播）；
/// 2. 只 `await` `CardsDb::load(locale, force = true)`；
/// 3. 待绑定的竞技场开局码再试一轮（dbfId → cardId 现在查得到了）；
/// 4. 重载本地 meta 并抬 `metaStatsRevision`（让 `buildState` 的记忆化失效）。
#[tauri::command]
pub async fn refresh_cards(app: AppHandle, window: Window) -> Result<Value, ()> {
    if let Some(denied) = crate::ipc::deny(window.label(), "refresh-cards") {
        return Ok(denied);
    }
    // AR-01：整段（读设置 / 下载 / 重建快照 / 重载 meta）都在阻塞线程池里
    crate::ipc::blocking(app, refresh_cards_blocking).await
}

fn refresh_cards_blocking(app: AppHandle) -> Value {
    let ctx = app.state::<AppContext>();
    let stores = ctx.stores();
    let (lang, demo_mode) = ctx.with(|c| {
        (
            c.settings.text("lang").to_string(),
            c.settings.flag("metaDemoMode"),
        )
    });
    let locale = hm_data::cards::CardsDb::locale_of(&lang).to_string();

    // 1. 衍生卡关系：不阻塞本条命令
    let related_stores = std::sync::Arc::clone(&stores);
    let related_app = app.clone();
    let related_file = crate::stores::user_related_file(stores.paths());
    let related_locale = locale.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let http = related_stores.http();
        let changed = related_stores.refresh_related(http.as_ref(), &related_file);
        if changed {
            crate::stores::push_cards_snapshot(&related_app, &related_locale);
            crate::app::broadcast(&related_app);
        }
    });

    // 2. 强制重拉卡库（分段加载：下载期间读者不被挡，AR-02）
    let http = stores.http();
    stores.load_cards(http.as_ref(), &locale, true);
    // 卡库整份换新 → 只读快照换新 → 推给 Tracker
    crate::stores::push_cards_snapshot(&app, &locale);

    // 3. 竞技场：挂起的开局码重投 + 稀有度折叠补做（C2-03 / C2-10）
    stores.retry_pending_arena_decks();

    // 4. 本地 meta 重载 + 版本号
    stores.reload_local_meta(demo_mode);
    crate::app::broadcast(&app);
    Value::Null
}

/// 通道 `get-card-details`：卡面详情（本地数据 + 可选外联插画）。
///
/// 返回形状与 TS `cardDetailsPayload` 逐字段对齐：
/// `{ card, parents, related, goldImage?, premiumImage?, dynamic }`；
/// `card` 查不到时为 `null`，缺省字段一律不占位。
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
    // AR-01：读 Ctx / 卡库与官网插画外联都在阻塞线程池里
    crate::ipc::blocking(app, move |app| {
        get_card_details_blocking(&app, card_id.as_ref(), premium.as_ref())
    })
    .await
}

fn get_card_details_blocking(
    app: &AppHandle,
    card_id: Option<&Value>,
    premium: Option<&Value>,
) -> Value {
    let ctx = app.state::<AppContext>();
    let id = validate::parse_card_id(card_id);
    let premium = validate::parse_premium(premium);
    if id.is_empty() {
        return Value::Null;
    }
    let stores = ctx.stores();
    let lang = ctx.with(|c| c.settings.text("lang").to_string());
    // 对局相关的动态关联（备牌区 / 减费 / 牌库池 / 预言 / 生成池）——纯内存运算，只取引擎锁（S5）
    let dynamic = ctx
        .engine()
        .read(|e| e.tracker().dynamic_related(&id))
        .flatten()
        .and_then(|d| serde_json::to_value(d).ok())
        .unwrap_or(Value::Null);
    let (card, dbf_id, name, parents, related) = stores.with_cards(|db| {
        let card = db.get(&id).map(|c| serde_json::to_value(c.to_lite()));
        let groups = db.related_groups(&id);
        (
            card.and_then(Result::ok),
            db.get(&id).map(|c| c.dbf_id),
            db.get(&id).map(|c| c.name.clone()),
            lite_list(&groups.parents),
            lite_list(&groups.tokens),
        )
    });

    // 品质卡才会外联；普通卡不占额度（与 TS 同）
    let eligible = hm_data::cards::official::official_premium_image_eligible(premium, dbf_id);
    let mut gold_image: Option<String> = None;
    let mut premium_image: Option<String> = None;
    if eligible && allow_art_fetch(app) {
        let (Some(dbf_id), Some(name), Some(quality)) = (dbf_id, name, premium) else {
            return details_payload(card, parents, related, None, None, dynamic);
        };
        let http = stores.http();
        let images = stores.with_official(|cache| {
            cache.images(
                http.as_ref(),
                dbf_id,
                &name,
                &lang,
                crate::logging::now_ms(),
            )
        });
        gold_image = images.as_ref().and_then(|i| i.image_gold.clone());
        premium_image =
            hm_data::cards::official::resolve_official_premium_image(images.as_ref(), quality);
    }
    details_payload(card, parents, related, gold_image, premium_image, dynamic)
}

fn lite_list(cards: &[hm_core::cards_db::CardData]) -> Vec<Value> {
    cards
        .iter()
        .filter_map(|c| serde_json::to_value(c.to_lite()).ok())
        .collect()
}

/// TS `cardDetailsPayload`。`dynamic` 来自对局态（`Tracker::dynamic_related`）。
fn details_payload(
    card: Option<Value>,
    parents: Vec<Value>,
    related: Vec<Value>,
    gold_image: Option<String>,
    premium_image: Option<String>,
    dynamic: Value,
) -> Value {
    let mut out = Map::new();
    out.insert("card".to_string(), card.unwrap_or(Value::Null));
    out.insert("parents".to_string(), Value::Array(parents));
    out.insert("related".to_string(), Value::Array(related));
    if let Some(v) = gold_image {
        out.insert("goldImage".to_string(), Value::from(v));
    }
    if let Some(v) = premium_image {
        out.insert("premiumImage".to_string(), Value::from(v));
    }
    out.insert("dynamic".to_string(), dynamic);
    Value::Object(out)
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
pub async fn toggle_secret(
    app: AppHandle,
    window: Window,
    card_id: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        toggle_secret_blocking(app.clone(), window, app.state::<AppContext>(), card_id)
    })
    .await
}

fn toggle_secret_blocking(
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
    // `hm_core::tracker::Tracker::toggle_secret`（经引擎宿主，只取引擎锁）
    ctx.engine().toggle_secret(&id);
    crate::app::broadcast(&app);
    Value::Null
}

/// 通道 `search-cards`：组卡器搜索。
///
/// 上限固定 80 条；`format === 2`（标准）在这一层再过一次系列闸门（与 TS 同）。
#[tauri::command]
pub async fn search_cards(
    app: AppHandle,
    window: Window,
    query: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        search_cards_blocking(window, app.state::<AppContext>(), query)
    })
    .await
}

fn search_cards_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    query: Option<Value>,
) -> Value {
    guard!(window, "search-cards");
    search_payload(&ctx.stores(), &validate::parse_card_search(query.as_ref()))
}

/// 组卡器搜索结果上限（渲染层不再保存这个数，截断与否看回包的 `truncated`）。
pub const SEARCH_CARDS_LIMIT: usize = 80;

/// `search-cards` 的业务体（与命令分开，便于用真卡库做行为测试）。
///
/// 回 `{ cards, truncated }`：多取一条判断是否还有更多（`truncated`），渲染层据此提示
/// 「结果已截断」，不再自己按条数猜。
pub(crate) fn search_payload(stores: &crate::stores::Stores, q: &Value) -> Value {
    let text = q["query"].as_str().unwrap_or("");
    let card_class = q["cardClass"].as_str().unwrap_or("");
    // 两个字符以下且没选职业时不搜（否则整库扫描）
    if text.chars().count() < 2 && card_class.is_empty() {
        return serde_json::to_value(hm_core::ipc::SearchCardsReply::default())
            .unwrap_or(Value::Null);
    }
    let filter = hm_data::cards::db::SearchFilter {
        card_class: non_empty(card_class),
        rarity: non_empty(q["rarity"].as_str().unwrap_or("")),
        card_type: non_empty(q["type"].as_str().unwrap_or("")),
        cost: non_empty(q["cost"].as_str().unwrap_or("")),
    };
    let standard_only = q["format"].as_i64() == Some(2);
    let (rows, truncated) = stores.with_cards(|db| {
        let mut hits = db.search_collectible(text, SEARCH_CARDS_LIMIT + 1, &filter);
        let truncated = hits.len() > SEARCH_CARDS_LIMIT;
        hits.truncate(SEARCH_CARDS_LIMIT);
        let rows = hits
            .into_iter()
            .filter(|c| !standard_only || db.is_standard_set_opt(c.set.as_deref()))
            .map(|c| hm_core::ipc::SearchCardRow {
                card_id: c.id.clone(),
                name: c.name.clone(),
                cost: c.cost,
                dbf_id: Some(c.dbf_id),
                rarity: c.rarity.clone(),
                card_class: c.card_class.clone(),
                card_type: c.card_type.clone(),
            })
            .collect::<Vec<_>>();
        (rows, truncated)
    });
    // 形状由契约类型定义（D-1 / S7：`hm_core::ipc::SearchCardsReply`，TS 从它生成）
    serde_json::to_value(hm_core::ipc::SearchCardsReply {
        cards: rows,
        truncated,
    })
    .unwrap_or(Value::Null)
}

fn non_empty(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_string())
}

/// 通道 `hero-dbf-for-class`：职业 → 默认英雄 dbfId。
///
/// 三个错误码是自定义的（不走 errno 映射）：`no-class` / `cards-unavailable` / `hero-missing`。
#[tauri::command]
pub async fn hero_dbf_for_class(
    app: AppHandle,
    window: Window,
    card_class: Option<Value>,
) -> Result<Value, ()> {
    crate::ipc::blocking(app, move |app| {
        hero_dbf_for_class_blocking(window, app.state::<AppContext>(), card_class)
    })
    .await
}

fn hero_dbf_for_class_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    card_class: Option<Value>,
) -> Value {
    guard!(window, "hero-dbf-for-class");
    hero_dbf_payload(
        &ctx.stores(),
        &validate::parse_hero_class(card_class.as_ref()),
    )
}

/// `hero-dbf-for-class` 的业务体。
pub(crate) fn hero_dbf_payload(stores: &crate::stores::Stores, klass: &str) -> Value {
    if klass.is_empty() {
        return reply::err("no-class");
    }
    let unavailable = stores
        .with_cards(|db| db.status != hm_data::cards::db::CardsDbStatus::Ready && db.count() == 0);
    if unavailable {
        return reply::err("cards-unavailable");
    }
    let dbf = stores.with_cards(|db| {
        hm_core::deckstring::hero_dbf_for_class(Some(klass), |id| db.get(id).map(|c| c.dbf_id))
    });
    match dbf {
        Some(dbf_id) => serde_json::to_value(hm_core::ipc::HeroDbfReply {
            ok: true,
            error: None,
            dbf_id: Some(dbf_id),
        })
        .unwrap_or(Value::Null),
        None => reply::err("hero-missing"),
    }
}

/// 通道 `get-deck-stats`：某套卡组的本地表现（只按活动集，不受战绩页筛选影响）。
#[tauri::command]
pub async fn get_deck_stats(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<DeckStatsReply>, ()> {
    crate::ipc::blocking_reply(app, move |app| {
        get_deck_stats_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

/// IR2-A-04 / IR2-C-05：回包是契约类型 `IpcReply<DeckStatsReply>`（成功 `{ ok: true, error: null, stats }`，
/// 失败 `baddata` / `forbidden` 信封），此前手拼 `json!`、渲染层手写 `DeckStatsVM`。
fn get_deck_stats_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<DeckStatsReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-deck-stats") {
        return IpcReply::Failed(denied);
    }
    let q = validate::parse_deck_stats_query(payload.as_ref());
    let code = q["deckCode"].as_str().unwrap_or("").to_string();
    if code.is_empty() {
        return IpcReply::failed("baddata");
    }
    let name = q["deckName"].as_str().unwrap_or("").to_string();
    let stats = ctx
        .stores()
        .with_matches(|m| m.deck_stats(&code, (!name.is_empty()).then_some(name.as_str())));
    IpcReply::Data(DeckStatsReply::of(stats))
}

#[cfg(test)]
mod tests {
    use super::{details_payload, hero_dbf_payload, search_payload};
    use crate::ipc::validate;
    use crate::stores::{test_load_cards, test_stores};
    use serde_json::json;

    /// 一小撮卡：火球术（法师）、中立随从、基础法师英雄。
    fn fixture() -> serde_json::Value {
        json!([
            { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "type": "SPELL",
              "rarity": "FREE", "cardClass": "MAGE", "set": "CORE", "collectible": true },
            { "id": "CS2_213", "dbfId": 1007, "name": "狂奔科多兽", "cost": 5, "type": "MINION",
              "rarity": "COMMON", "cardClass": "NEUTRAL", "set": "LEGACY", "collectible": true,
              "attack": 3, "health": 5 },
            { "id": "HERO_08", "dbfId": 637, "name": "吉安娜·普罗德摩尔", "cost": 0,
              "type": "HERO", "cardClass": "MAGE", "set": "CORE", "collectible": true }
        ])
    }

    #[test]
    fn search_requires_two_chars_or_a_class() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(&s, &fixture());
        let one_char = search_payload(&s, &validate::parse_card_search(Some(&json!("火"))));
        assert_eq!(
            one_char,
            json!({ "cards": [], "truncated": false }),
            "少于两字且没选职业不搜"
        );
        let hit = search_payload(&s, &validate::parse_card_search(Some(&json!("火球"))));
        assert_eq!(hit["truncated"], json!(false));
        let rows = hit["cards"].as_array().expect("数组");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["cardId"], json!("CS2_029"));
        assert_eq!(rows[0]["dbfId"], json!(315));
        assert_eq!(rows[0]["cardClass"], json!("MAGE"));
        assert!(rows[0].get("health").is_none(), "搜索结果不带攻血");
    }

    /// WP-1D 遗留：截断与否由主进程直接告诉渲染层（`truncated`），渲染层不再按条数猜
    /// （以前两边各写一份 80，改一边就对不上）。
    #[test]
    fn search_reports_truncation_explicitly() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        let many: Vec<serde_json::Value> = (0..=super::SEARCH_CARDS_LIMIT)
            .map(|i| {
                json!({ "id": format!("TST_{i:03}"), "dbfId": 90_000 + i, "name": format!("测试卡{i}"),
                        "cost": 1, "type": "MINION", "rarity": "COMMON", "cardClass": "NEUTRAL",
                        "set": "CORE", "collectible": true })
            })
            .collect();
        test_load_cards(&s, &serde_json::Value::Array(many));
        let hit = search_payload(&s, &validate::parse_card_search(Some(&json!("测试"))));
        assert_eq!(hit["truncated"], json!(true), "多于上限的结果要标截断");
        assert_eq!(
            hit["cards"].as_array().map(Vec::len),
            Some(super::SEARCH_CARDS_LIMIT)
        );
        let exact = search_payload(&s, &validate::parse_card_search(Some(&json!("测试卡7"))));
        assert_eq!(exact["truncated"], json!(false), "没到上限不算截断");
    }

    #[test]
    fn search_filters_by_class() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(&s, &fixture());
        let q = validate::parse_card_search(Some(&json!({ "cardClass": "mage" })));
        let rows = search_payload(&s, &q);
        let ids: Vec<&str> = rows["cards"]
            .as_array()
            .expect("数组")
            .iter()
            .filter_map(|r| r["cardId"].as_str())
            .collect();
        // 法师 + 中立都算法师可用；英雄牌不进搜索结果
        assert!(ids.contains(&"CS2_029"));
        assert!(ids.contains(&"CS2_213"));
        assert!(!ids.contains(&"HERO_08"));
    }

    #[test]
    fn hero_dbf_error_codes_are_the_custom_three() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        // 空职业
        assert_eq!(
            hero_dbf_payload(&s, ""),
            json!({"ok": false, "error": "no-class"})
        );
        // 卡库未就绪
        assert_eq!(
            hero_dbf_payload(&s, "MAGE"),
            json!({"ok": false, "error": "cards-unavailable"})
        );
        test_load_cards(&s, &fixture());
        let ok = hero_dbf_payload(&s, "MAGE");
        assert_eq!(ok["ok"], json!(true));
        assert_eq!(ok["dbfId"], json!(637));
        assert_eq!(ok["error"], json!(null));
        // 有卡库但没有这个职业的基础英雄
        assert_eq!(
            hero_dbf_payload(&s, "PRIEST"),
            json!({"ok": false, "error": "hero-missing"})
        );
    }

    /// 缺省字段不占位：没有品质图时 `goldImage` / `premiumImage` 两个键都不出现。
    #[test]
    fn details_payload_omits_absent_images() {
        let plain = details_payload(
            Some(json!({"cardId": "CS2_029"})),
            vec![],
            vec![],
            None,
            None,
            json!(null),
        );
        assert!(plain.get("goldImage").is_none());
        assert!(plain.get("premiumImage").is_none());
        // 不在对局中时 `dynamic` 为 null，但键必须在（TS 同）
        assert_eq!(plain["dynamic"], json!(null));
        assert_eq!(plain["parents"], json!([]));
        let gold = details_payload(
            None,
            vec![],
            vec![],
            Some("g.png".into()),
            None,
            json!({ "kind": "sideboard", "cards": [] }),
        );
        assert_eq!(gold["card"], json!(null));
        assert_eq!(gold["goldImage"], json!("g.png"));
        assert!(gold.get("premiumImage").is_none());
        assert_eq!(gold["dynamic"]["kind"], json!("sideboard"));
    }

    /// 卡组战绩只按活动集；没有卡组码时回 `baddata`。
    #[test]
    fn deck_stats_scope_is_active_only() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        let stats = s.with_matches(|m| m.deck_stats("AAECAQcGkAI=", None));
        assert_eq!(stats.scope, "active");
        assert_eq!(stats.total, 0);
        let q = validate::parse_deck_stats_query(Some(&json!("")));
        assert_eq!(q["deckCode"], json!(""), "空码 → 命令回 baddata");
    }
}
