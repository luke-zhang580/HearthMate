//! 卡库相关命令（TS `mainIpcHandlers.registerCardIpc`）。
//!
//! 卡库本体是 [`crate::stores::Stores::cards`]（`hm_data::cards::CardsDb`）。
//! 走网的两条（`refresh-cards` 的下载、`get-card-details` 的官网品质图）都在
//! `spawn_blocking` 里跑——`HttpClient` 是阻塞接口，占着 tokio 工作线程会把 IPC 卡住。
//!
//! 回包全部是契约类型（WASM 批 0 ①，IR2-A-04）：`refresh-cards` / `toggle-secret` 是 `IpcReply<()>`（`null`），
//! `get-card-details` 是 `IpcReply<Option<CardDetailVM>>`（空卡 id 为 `null`），`search-cards` 是
//! `IpcReply<SearchCardsReply>`，`hero-dbf-for-class` 是 `HeroDbfReply`，`get-deck-stats` 是 `IpcReply<DeckStatsReply>`。

// Tauri 的**异步**命令一旦带上 `State<'_, _>` 这样的生命周期参数，返回类型就必须是
// `Result<_, E>`（否则 `#[tauri::command]` 展开时借用活不过 future）。我们这几条命令
// 从不返回 `Err`——失败一律走回包里的 `{ok:false,error}` 形状，与同步命令一致。
// 因此这里的 `Result<_, ()>` 是纯粹的类型学噪声，显式豁免。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]

use hm_core::ipc::{DeckStatsReply, HeroDbfReply, IpcReply, SearchCardRow, SearchCardsReply};
use hm_core::types::{CardDetailVM, CardLiteVM, DynamicRelatedVM};
use serde_json::Value;
use tauri::{AppHandle, Manager as _, State, Window};

use crate::context::AppContext;
use crate::ipc::validate;

/// 通道 `refresh-cards`：重新拉取 / 重建卡库。成功**无返回值**（线上 `null`，TS handler 也不返回）。
///
/// 副作用顺序（基本同 TS）：
/// 1. 只等 `CardsDb::load(locale, force = true)`；
/// 2. `refresh_related` 是 fire-and-forget（官网卡牌库 API，慢且可失败，完成后自己广播）——真机验收 H-2 起在卡库
///    加载**之后**才派出：它全程持 `cards_load_gate`，先派出时可能先拿到闸门，断网时卡库下载要排在它的
///    3 次重试之后，「刷新卡牌数据」迟迟没有结论（TS 无此闸门，两者并行）；
/// 3. 待绑定的竞技场开局码再试一轮（dbfId → cardId 现在查得到了）；
/// 4. 重载本地 meta 并抬 `metaStatsRevision`（让 `buildState` 的记忆化失效）。
///
/// r13（b2-09）：本次强制下载失败（卡库留着 `error`）时，副作用照跑完，回失败信封
/// `{ ok: false, error: "download", reason }`——`reason` 是宿主按原文判定的短因（[`refresh_failed_reply`]，与状态行
/// `cards.error{err}` 同一个 `status_page::user_err`）。出货 TS 渲染层不读这个回包（`runRefreshCards` 只在 reject 时
/// 提示），可见行为不变；WASM 状态页按它写「卡牌数据加载失败：短因」。
#[tauri::command]
pub async fn refresh_cards(app: AppHandle, window: Window) -> Result<IpcReply<()>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "refresh-cards") {
        return Ok(IpcReply::Failed(denied));
    }
    // AR-01：整段（读设置 / 下载 / 重建快照 / 重载 meta）都在阻塞线程池里
    crate::ipc::blocking_reply(app, refresh_cards_blocking).await
}

fn refresh_cards_blocking(app: AppHandle) -> IpcReply<()> {
    let ctx = app.state::<AppContext>();
    let stores = ctx.stores();
    let (lang, demo_mode) = ctx.with(|c| {
        (
            c.settings.text("lang").to_string(),
            c.settings.flag("metaDemoMode"),
        )
    });
    let locale = hm_data::cards::CardsDb::locale_of(&lang).to_string();

    // 1. 强制重拉卡库（分段加载：下载期间读者不被挡，AR-02）
    let http = stores.http();
    stores.load_cards(http.as_ref(), &locale, true);
    // 卡库整份换新 → 只读快照换新 → 推给 Tracker
    crate::store_tasks::push_cards_snapshot(&app, &locale);

    // 2. 衍生卡关系：不阻塞本条命令；卡库加载完才派出，不与它抢 `cards_load_gate`（真机验收 H-2）
    let related_stores = std::sync::Arc::clone(&stores);
    let related_app = app.clone();
    let related_file = crate::stores::user_related_file(stores.paths());
    let related_locale = locale.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let http = related_stores.http();
        let changed = related_stores.refresh_related(http.as_ref(), &related_file);
        if changed {
            crate::store_tasks::push_cards_snapshot(&related_app, &related_locale);
            crate::bus::broadcast(&related_app);
        }
    });

    // 3. 竞技场：挂起的开局码重投 + 稀有度折叠补做（C2-03 / C2-10）
    stores.retry_pending_arena_decks();

    // 4. 本地 meta 重载 + 版本号
    stores.reload_local_meta(demo_mode);
    crate::bus::broadcast(&app);
    // 本次下载失败：卡库只在成功装上新表时清 `error`（`mark_loaded`），强制下载失败时写上原文
    let failed = stores.with_cards(|db| db.error.clone());
    refresh_failed_reply(failed.as_deref())
}

/// `refresh-cards` 的回包（r13，b2-09）：本次强制下载留下的错误原文为空 → 成功（线上 `null`）；否则失败信封
/// `{ ok: false, error: "download", reason: <短因> }`，短因与状态行同一个 `status_page::user_err`（TS `userErrText` 口径）。
fn refresh_failed_reply(error: Option<&str>) -> IpcReply<()> {
    match error.filter(|e| !crate::status_page::js_trim(e).is_empty()) {
        None => IpcReply::Data(()),
        Some(raw) => IpcReply::Failed(
            hm_core::ipc::IpcResult::failure("download")
                .with_reason(crate::status_page::user_err(raw)),
        ),
    }
}

/// 通道 `get-card-details`：卡面详情（本地数据 + 可选外联插画）。
///
/// 返回形状与 TS `cardDetailsPayload` 逐字段对齐（契约 `CardDetailVM`）：
/// `{ card, parents, related, goldImage?, premiumImage?, dynamic }`；
/// `card` / `dynamic` 查不到时为 `null`（恒写出），两张品质图缺省不占位；卡 id 为空时整条回 `null`。
#[tauri::command]
pub async fn get_card_details(
    app: AppHandle,
    window: Window,
    card_id: Option<Value>,
    premium: Option<Value>,
) -> Result<IpcReply<Option<CardDetailVM>>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-card-details") {
        return Ok(IpcReply::Failed(denied));
    }
    // AR-01：读 Ctx / 卡库与官网插画外联都在阻塞线程池里
    crate::ipc::blocking_reply(app, move |app| {
        IpcReply::Data(get_card_details_blocking(
            &app,
            card_id.as_ref(),
            premium.as_ref(),
        ))
    })
    .await
}

fn get_card_details_blocking(
    app: &AppHandle,
    card_id: Option<&Value>,
    premium: Option<&Value>,
) -> Option<CardDetailVM> {
    let ctx = app.state::<AppContext>();
    let id = validate::parse_card_id(card_id);
    let premium = validate::parse_premium(premium);
    if id.is_empty() {
        return None;
    }
    let stores = ctx.stores();
    let lang = ctx.with(|c| c.settings.text("lang").to_string());
    // 对局相关的动态关联（备牌区 / 减费 / 牌库池 / 预言 / 生成池）——纯内存运算，只取引擎锁（S5）
    let dynamic = ctx
        .engine()
        .read(|e| e.tracker().dynamic_related(&id))
        .flatten();
    let (card, dbf_id, name, parents, related) = stores.with_cards(|db| {
        let groups = db.related_groups(&id);
        (
            db.get(&id).map(|c| c.to_lite()),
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
            return Some(details_payload(card, parents, related, None, None, dynamic));
        };
        let images = official_images(&stores, dbf_id, &name, &lang);
        gold_image = images.as_ref().and_then(|i| i.image_gold.clone());
        premium_image =
            hm_data::cards::official::resolve_official_premium_image(images.as_ref(), quality);
    }
    Some(details_payload(
        card,
        parents,
        related,
        gold_image,
        premium_image,
        dynamic,
    ))
}

/// 品质卡的官网卡图（外审 A15）：`official` 锁内只查缓存 / 写回，**出网在锁外**。
///
/// 此前整段 `OfficialImagesCache::images` 持着 `official` 锁出网（单次至多 15 s、带重试），并发的
/// 品质卡详情——哪怕命中缓存——都排在它后面。现在三段：锁内 `lookup`（命中 / 熔断直接给结果）→
/// 放锁 `run` 出网 → 再取锁 `commit`（核对出网期间同键是否已被并发写入，有效命中以先到的为准）。
fn official_images(
    stores: &crate::stores::Stores,
    dbf_id: i64,
    name: &str,
    lang: &str,
) -> Option<hm_data::cards::official::OfficialImages> {
    use hm_data::cards::official::OfficialLookup;
    let now = crate::logging::now_ms();
    match stores.with_official(|cache| cache.lookup(dbf_id, name, lang, now)) {
        OfficialLookup::Ready(images) => images,
        OfficialLookup::Fetch(fetch) => {
            let fetched = fetch.run(stores.http().as_ref());
            stores.with_official(|cache| cache.commit(fetched, crate::logging::now_ms()))
        }
    }
}

fn lite_list(cards: &[hm_core::cards_db::CardData]) -> Vec<CardLiteVM> {
    cards
        .iter()
        .map(hm_core::cards_db::CardData::to_lite)
        .collect()
}

/// TS `cardDetailsPayload`（契约 `CardDetailVM`，字段序即原手拼 Map 的键序）。`dynamic` 来自对局态
/// （`Tracker::dynamic_related`）；`card` / `dynamic` 为 `None` 时写出 `null`，两张品质图为 `None` 时不写。
fn details_payload(
    card: Option<CardLiteVM>,
    parents: Vec<CardLiteVM>,
    related: Vec<CardLiteVM>,
    gold_image: Option<String>,
    premium_image: Option<String>,
    dynamic: Option<DynamicRelatedVM>,
) -> CardDetailVM {
    CardDetailVM {
        card,
        parents,
        related,
        gold_image,
        premium_image,
        dynamic,
    }
}

/// 取一次外联额度。限流器装在 `AppHandle` 的托管状态里（每进程一份）。
fn allow_art_fetch(app: &AppHandle) -> bool {
    use tauri::Manager as _;
    let Some(limiter) = app.try_state::<crate::card_art::CardArtLimiter>() else {
        // 没装限流器就不放行外联：宁可少一张插画，也不给一条无限制的出网通道
        return false;
    };
    let now = crate::logging::now_ms();
    // 毒化照用（IR2-J-09 源码守卫口径：不写 `lock().map(..)`）
    let (mut guard, _) = crate::supervise::lock_recover(&limiter.0);
    guard.allow(now)
}

/// 通道 `toggle-secret`：悬浮层点掉 / 点亮一条奥秘（无返回值，线上 `null`）。
#[tauri::command]
pub async fn toggle_secret(
    app: AppHandle,
    window: Window,
    card_id: Option<Value>,
) -> Result<IpcReply<()>, ()> {
    crate::ipc::blocking_reply(app, move |app| {
        toggle_secret_blocking(app.clone(), window, app.state::<AppContext>(), card_id)
    })
    .await
}

fn toggle_secret_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    card_id: Option<Value>,
) -> IpcReply<()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "toggle-secret") {
        return IpcReply::Failed(denied);
    }
    let id = validate::parse_card_id(card_id.as_ref());
    if id.is_empty() {
        return IpcReply::Data(());
    }
    // `hm_core::tracker::Tracker::toggle_secret`（经引擎宿主，只取引擎锁）
    ctx.engine().toggle_secret(&id);
    crate::bus::broadcast(&app);
    IpcReply::Data(())
}

/// 通道 `search-cards`：组卡器搜索。
///
/// 上限固定 80 条；`format === 2`（标准）在这一层再过一次系列闸门（与 TS 同）。
#[tauri::command]
pub async fn search_cards(
    app: AppHandle,
    window: Window,
    query: Option<Value>,
) -> Result<IpcReply<SearchCardsReply>, ()> {
    crate::ipc::blocking_reply(app, move |app| {
        search_cards_blocking(window, app.state::<AppContext>(), query)
    })
    .await
}

fn search_cards_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    query: Option<Value>,
) -> IpcReply<SearchCardsReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "search-cards") {
        return IpcReply::Failed(denied);
    }
    IpcReply::Data(search_payload(
        &ctx.stores(),
        &validate::parse_card_search(query.as_ref()),
    ))
}

/// 组卡器搜索结果上限（渲染层不再保存这个数，截断与否看回包的 `truncated`）。
pub const SEARCH_CARDS_LIMIT: usize = 80;

/// `search-cards` 的业务体（与命令分开，便于用真卡库做行为测试）。
///
/// 回 `{ cards, truncated }`：多取一条判断是否还有更多（`truncated`），渲染层据此提示
/// 「结果已截断」，不再自己按条数猜。
pub(crate) fn search_payload(stores: &crate::stores::Stores, q: &Value) -> SearchCardsReply {
    let text = q["query"].as_str().unwrap_or("");
    let card_class = q["cardClass"].as_str().unwrap_or("");
    // 两个字符以下且没选职业时不搜（否则整库扫描）
    if text.chars().count() < 2 && card_class.is_empty() {
        return SearchCardsReply::default();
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
            .map(|c| SearchCardRow {
                standard_legal: db.standard_legality(c.set.as_deref()),
                card_id: c.id.clone(),
                name: c.name.clone(),
                cost: c.cost,
                dbf_id: Some(c.dbf_id),
                rarity: c.rarity.clone(),
                card_class: c.card_class.clone(),
                card_type: c.card_type.clone(),
                // NEW-w2-deck-matches-01：多职业牌带上全部职业，组卡器判职业冲突与搜卡命中同口径
                classes: c.classes.clone().filter(|v| !v.is_empty()),
            })
            .collect::<Vec<_>>();
        (rows, truncated)
    });
    // 形状由契约类型定义（D-1 / S7：`hm_core::ipc::SearchCardsReply`，TS 从它生成）
    SearchCardsReply {
        cards: rows,
        truncated,
    }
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
) -> Result<HeroDbfReply, ()> {
    crate::ipc::blocking_reply(app, move |app| {
        hero_dbf_for_class_blocking(window, app.state::<AppContext>(), card_class)
    })
    .await
}

fn hero_dbf_for_class_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    card_class: Option<Value>,
) -> HeroDbfReply {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "hero-dbf-for-class") {
        return denied.into();
    }
    hero_dbf_payload(
        &ctx.stores(),
        &validate::parse_hero_class(card_class.as_ref()),
    )
}

/// `{ ok: false, error: <码> }`（`HeroDbfReply` 的失败形状，与 `IpcResult::failure` 同字节；原 `reply::err`）。
fn hero_dbf_failed(code: &str) -> HeroDbfReply {
    hm_core::ipc::IpcResult::failure(code).into()
}

/// `hero-dbf-for-class` 的业务体。
pub(crate) fn hero_dbf_payload(stores: &crate::stores::Stores, klass: &str) -> HeroDbfReply {
    if klass.is_empty() {
        return hero_dbf_failed("no-class");
    }
    let unavailable = stores
        .with_cards(|db| db.status != hm_data::cards::db::CardsDbStatus::Ready && db.count() == 0);
    if unavailable {
        return hero_dbf_failed("cards-unavailable");
    }
    let dbf = stores.with_cards(|db| {
        hm_core::deckstring::hero_dbf_for_class(Some(klass), |id| db.get(id).map(|c| c.dbf_id))
    });
    match dbf {
        Some(dbf_id) => HeroDbfReply {
            ok: true,
            error: None,
            dbf_id: Some(dbf_id),
        },
        None => hero_dbf_failed("hero-missing"),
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

/// `card-art:` 协议处理器（**异步**版，AR-03）：读盘放进 `spawn_blocking`，webview / UI 线程只负责转交。
///
/// 从 card_art.rs 挪来（WP-2C W1 / P1-4，切法 B5）：取 `AppContext` 的这一步留在宿主侧，card_art 只剩协议
/// 业务体 [`crate::card_art::respond`]（经 [`crate::card_art::ArtSink`] 拿存储），不再引用 context / stores。
/// 由 `lib.rs` 的 `register_asynchronous_uri_scheme_protocol(card_art::SCHEME, …)` 注册。
pub fn card_art_protocol<R: tauri::Runtime>(
    ctx: tauri::UriSchemeContext<'_, R>,
    request: tauri::http::Request<Vec<u8>>,
    responder: tauri::UriSchemeResponder,
) {
    let stores = ctx
        .app_handle()
        .try_state::<AppContext>()
        .map(|c| c.stores());
    let path = request.uri().path().to_string();
    tauri::async_runtime::spawn_blocking(move || {
        responder.respond(crate::card_art::respond(stores.as_ref(), &path));
    });
}

#[cfg(test)]
mod tests {
    use super::{details_payload, hero_dbf_payload};
    use crate::ipc::validate;
    use crate::stores::{test_load_cards, test_stores, Stores};
    use hm_core::ipc::{IpcReply, SearchCardsReply};
    use hm_core::types::{CardDetailVM, CardLiteVM, DynamicRelatedKind, DynamicRelatedVM};
    use serde_json::json;

    /// 回包的线上形状（命令经 Tauri 序列化出去的就是它）。
    fn wire<T: serde::Serialize>(x: &T) -> serde_json::Value {
        serde_json::to_value(x).expect("序列化")
    }

    /// `search-cards` 的线上形状（回包类型化后照旧按 JSON 断言）。
    fn search_payload(s: &Stores, q: &serde_json::Value) -> serde_json::Value {
        wire(&super::search_payload(s, q))
    }

    /// 外审 A15：官网检索在途（HTTP 桩卡在闸门上）时，`official` 锁 100 ms 内取得到——以前整段持锁
    /// 出网，并发的品质卡详情（哪怕命中缓存）都排在它后面。放行后结果照常写回，再查命中、不再出网。
    #[test]
    fn official_fetch_runs_outside_the_cache_lock() {
        use crate::test_support::{within, GatedHttp};
        use std::sync::Arc;
        use std::time::Duration;
        const GOLD: &str = "https://d15f34w2p8l1cc.cloudfront.net/hearthstone/g.png";
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        let body = json!({ "cards": [{ "id": 7, "imageGold": GOLD }] }).to_string();
        let (http, entered) = GatedHttp::new(move |_| Ok(body.clone().into_bytes()));
        stores.set_http_for_test(http.clone());
        let miss = {
            let stores = Arc::clone(&stores);
            std::thread::spawn(move || super::official_images(&stores, 7, "Gilded", "en"))
        };
        entered
            .recv_timeout(Duration::from_secs(10))
            .expect("检索没发出去");
        let probed = within(Duration::from_millis(100), {
            let stores = Arc::clone(&stores);
            move || stores.with_official(|c| c.len())
        });
        http.open();
        let (len, _) = probed.expect("官网检索在途时 official 锁被挡住（>100 ms）");
        assert_eq!(len, 0, "在途时还没写回");
        let images = miss.join().expect("检索线程").expect("命中");
        assert_eq!(images.image_gold.as_deref(), Some(GOLD));
        assert_eq!(stores.with_official(|c| c.len()), 1, "放行后写回缓存");
        assert!(super::official_images(&stores, 7, "Gilded", "en").is_some());
        assert_eq!(
            http.calls.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "命中缓存不再出网"
        );
    }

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

    /// NEW-w2-deck-matches-01：双职业牌按卡库 `classes` 搜得到，回包也带上全部职业；组卡器规则
    /// （`deck_rules::draft_problems`）据此不报职业冲突。单职业牌不带 `classes`，线上字节不变
    /// （见 `hero_dbf_and_search_replies_keep_the_wire_bytes`）。
    #[test]
    fn search_rows_carry_multi_class_for_the_builder_rules() {
        use hm_core::deck_rules::{draft_problems, DraftCard, DraftProblem};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "TST_DUAL", "dbfId": 900, "name": "错配化石", "cost": 2, "type": "SPELL",
                  "rarity": "COMMON", "cardClass": "HUNTER", "classes": ["DEATHKNIGHT", "HUNTER"],
                  "set": "CORE", "collectible": true },
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "type": "SPELL",
                  "rarity": "FREE", "cardClass": "MAGE", "set": "CORE", "collectible": true }
            ]),
        );
        let q = validate::parse_card_search(Some(&json!({ "cardClass": "DEATHKNIGHT" })));
        let reply = super::search_payload(&s, &q);
        let dual = reply
            .cards
            .iter()
            .find(|r| r.card_id == "TST_DUAL")
            .expect("双职业牌按 classes 命中死亡骑士");
        assert_eq!(
            dual.classes,
            Some(vec!["DEATHKNIGHT".to_string(), "HUNTER".to_string()])
        );
        assert!(
            reply.cards.iter().all(|r| r.card_id != "CS2_029"),
            "法师牌不进死亡骑士的结果"
        );
        let draft = vec![DraftCard {
            count: 2,
            ..DraftCard::from_search_row(dual).expect("有 dbfId")
        }];
        assert!(
            !draft_problems(&draft, "DEATHKNIGHT").contains(&DraftProblem::ClassConflict),
            "搜得到的双职业牌不报职业冲突"
        );
        assert!(draft_problems(&draft, "MAGE").contains(&DraftProblem::ClassConflict));
        let fireball = search_payload(&s, &validate::parse_card_search(Some(&json!("火球"))));
        assert!(
            fireball["cards"][0].get("classes").is_none(),
            "单职业牌不带 classes：{fireball}"
        );
    }

    #[test]
    fn hero_dbf_error_codes_are_the_custom_three() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        // 空职业
        assert_eq!(
            wire(&hero_dbf_payload(&s, "")),
            json!({"ok": false, "error": "no-class"})
        );
        // 卡库未就绪
        assert_eq!(
            wire(&hero_dbf_payload(&s, "MAGE")),
            json!({"ok": false, "error": "cards-unavailable"})
        );
        test_load_cards(&s, &fixture());
        let ok = wire(&hero_dbf_payload(&s, "MAGE"));
        assert_eq!(ok["ok"], json!(true));
        assert_eq!(ok["dbfId"], json!(637));
        assert_eq!(ok["error"], json!(null));
        // 有卡库但没有这个职业的基础英雄
        assert_eq!(
            wire(&hero_dbf_payload(&s, "PRIEST")),
            json!({"ok": false, "error": "hero-missing"})
        );
    }

    /// `hero-dbf-for-class` / `search-cards` 的回包逐字节同原手拼（键序、`error` 恒写出），读回不变；越权信封同字节。
    #[test]
    fn hero_dbf_and_search_replies_keep_the_wire_bytes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(&s, &fixture());
        let ok = hero_dbf_payload(&s, "MAGE");
        let text = serde_json::to_string(&ok).expect("序列化");
        assert_eq!(text, r#"{"ok":true,"error":null,"dbfId":637}"#);
        let back: hm_core::ipc::HeroDbfReply = serde_json::from_str(&text).expect("读回");
        assert_eq!(back, ok);
        let denied: hm_core::ipc::HeroDbfReply =
            hm_core::ipc::IpcResult::failure("forbidden").into();
        assert_eq!(
            serde_json::to_string(&denied).expect("序列化"),
            r#"{"ok":false,"error":"forbidden"}"#
        );

        let hit = super::search_payload(&s, &validate::parse_card_search(Some(&json!("火球"))));
        let reply = IpcReply::Data(hit);
        let text = serde_json::to_string(&reply).expect("序列化");
        assert_eq!(
            text,
            r#"{"cards":[{"cardId":"CS2_029","name":"火球术","cost":4,"dbfId":315,"rarity":"FREE","cardClass":"MAGE","type":"SPELL"}],"truncated":false}"#
        );
        let back: IpcReply<SearchCardsReply> = serde_json::from_str(&text).expect("读回");
        assert_eq!(back, reply);
    }

    /// 缺省字段不占位：没有品质图时 `goldImage` / `premiumImage` 两个键都不出现；`card` / `dynamic` 缺省时恒写出
    /// `null`（原手拼 Map 的口径，键序 `card, parents, related, goldImage?, premiumImage?, dynamic`）。
    #[test]
    fn details_payload_omits_absent_images() {
        let fireball = CardLiteVM {
            card_id: "CS2_029".into(),
            ..CardLiteVM::default()
        };
        let plain_typed = details_payload(Some(fireball), vec![], vec![], None, None, None);
        let plain = wire(&plain_typed);
        assert!(plain.get("goldImage").is_none());
        assert!(plain.get("premiumImage").is_none());
        // 不在对局中时 `dynamic` 为 null，但键必须在（TS 同）
        assert_eq!(plain["dynamic"], json!(null));
        assert_eq!(plain["parents"], json!([]));
        assert_eq!(
            serde_json::to_string(&plain_typed).expect("序列化"),
            r#"{"card":{"cardId":"CS2_029","name":"","cost":0},"parents":[],"related":[],"dynamic":null}"#
        );
        let gold_typed = details_payload(
            None,
            vec![],
            vec![],
            Some("g.png".into()),
            None,
            Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Sideboard,
                ..DynamicRelatedVM::default()
            }),
        );
        let gold = wire(&gold_typed);
        assert_eq!(gold["card"], json!(null));
        assert_eq!(gold["goldImage"], json!("g.png"));
        assert!(gold.get("premiumImage").is_none());
        assert_eq!(gold["dynamic"]["kind"], json!("sideboard"));
        let keys: Vec<&str> = gold
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["card", "parents", "related", "goldImage", "dynamic"]);
        // 回包 `IpcReply<Option<CardDetailVM>>`：空卡 id 是 `null`，有卡时读回不变
        let none: IpcReply<Option<CardDetailVM>> = IpcReply::Data(None);
        assert_eq!(serde_json::to_string(&none).expect("序列化"), "null");
        let reply = IpcReply::Data(Some(gold_typed));
        let back: IpcReply<Option<CardDetailVM>> =
            serde_json::from_value(wire(&reply)).expect("读回");
        assert_eq!(back, reply);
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

    /// r13 b2-09：`refresh-cards` 本次强制下载失败 → 失败信封带宿主短因（与状态行 `cards.error{err}` 同一个
    /// `user_err`，TS `userErrText` 口径）；没有错误原文（或只剩空白）→ 成功 `null`，线上字节与旧版相同。
    #[test]
    fn refresh_reply_carries_the_short_reason_of_a_failed_download() {
        use hm_core::types::UiText;
        assert_eq!(wire(&super::refresh_failed_reply(None)), json!(null));
        assert_eq!(wire(&super::refresh_failed_reply(Some("  "))), json!(null));
        let failed = super::refresh_failed_reply(Some(
            "error sending request for url (https://api.hearthstonejson.com/v1/latest/zhCN/cards.json): dns error",
        ));
        assert_eq!(
            wire(&failed),
            json!({ "ok": false, "error": "download", "reason": { "key": "err.kind.net" } })
        );
        // 认不出、也不像系统错误串的原文（宿主已本地化 / 短码）原样作短因
        match super::refresh_failed_reply(Some("HTTP 503")) {
            IpcReply::Failed(f) => assert_eq!(f.reason.as_deref(), Some(&UiText::raw("HTTP 503"))),
            IpcReply::Data(()) => panic!("有错误原文应回失败信封"),
        }
        // 像系统错误串（Windows 路径）但认不出种类 → 通用「发生错误」
        match super::refresh_failed_reply(Some("weird failure at C:\\cards\\x.json")) {
            IpcReply::Failed(f) => {
                assert_eq!(f.reason.as_deref(), Some(&UiText::key("err.kind.other")));
            }
            IpcReply::Data(()) => panic!("有错误原文应回失败信封"),
        }
    }
}
