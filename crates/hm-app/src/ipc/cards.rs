//! 卡库相关命令。
//!
//! 卡库本体是 `crate::stores::Stores::cards`（`hm_data::cards::CardsDb`）。
//! `refresh-cards` 的下载在 `spawn_blocking` 里跑——`HttpClient` 是阻塞接口，占着 tokio 工作线程会把 IPC 卡住；
//! `get-card-details` 只读本地卡库与引擎，卡图（含品质图）由 `card-art:` 协议另行回源。
//!
//! 回包全部是契约类型：`refresh-cards` / `toggle-secret` 是 `IpcReply<()>`（`null`），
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

use hm_contract::ipc::{
    DeckStatsBatchReply, DeckStatsReply, HeroDbfReply, IpcErrorCode, IpcReply, SearchCardRow,
    SearchCardsReply,
};
use hm_contract::types::{CardDetailVM, CardLiteVM};
use hm_core::tracker::card_details::CardRelatedContext;
use hm_domain::ipc_validate as validate;
use serde_json::Value;
use tauri::{AppHandle, Manager as _, State, Window};

use crate::context::AppContext;

/// 通道 `refresh-cards`：重新拉取 / 重建卡库，成功回包不携带额外数据。
///
/// 副作用顺序：
/// 1. 只等 `CardsDb::load(locale, force = true)`；
/// 2. `refresh_related` 在卡库加载**之后**异步派出，完成后自行广播；它持有 `cards_load_gate`，
///    若先派出，卡库下载可能排在衍生关系请求与重试之后，因此此处不让两者争抢加载顺序；
/// 3. 待绑定的竞技场开局码再试一轮（dbfId → cardId 现在查得到了）；
/// 4. 重载本地 meta 并抬 `metaStatsRevision`（使状态分片的记忆化失效）。
///
/// 本次强制下载失败（卡库留着 `error`）时，副作用照跑完，回失败信封
/// `{ ok: false, error: "download", reason }`——`reason` 是宿主按原文判定的短因（`refresh_failed_reply`，与状态行
/// `cards.error{err}` 同一个 `status_page::user_err`）；状态页据失败信封显示短因。
#[tauri::command]
pub async fn refresh_cards(app: AppHandle, window: Window) -> Result<IpcReply<()>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "refresh-cards") {
        return Ok(IpcReply::Failed(denied));
    }
    // 整段（读设置 / 下载 / 重建快照 / 重载 meta）都在阻塞线程池里
    crate::ipc::blocking(app, refresh_cards_blocking).await
}

fn refresh_cards_blocking(app: AppHandle) -> IpcReply<()> {
    let ctx = app.state::<AppContext>();
    let stores = ctx.stores();
    let lang = ctx.read_settings(|c| c.settings.text("lang").to_string());
    let locale = hm_data::cards::CardsDb::locale_of(&lang).to_string();

    // 1. 强制重拉卡库（分段加载：下载期间读者不被挡）
    let http = stores.http();
    let cards_changed = stores.load_cards(http.as_ref(), &locale, true);
    // 卡库整份换新 → 只读快照换新 → 推给 Tracker
    if cards_changed {
        crate::store_tasks::push_cards_snapshot(&app);
    }

    // 2. 衍生卡关系：不阻塞本条命令；卡库加载完才派出，不与它抢 `cards_load_gate`
    let related_stores = std::sync::Arc::clone(&stores);
    let related_app = app.clone();
    let related_file = crate::stores::user_related_file(stores.paths());
    tauri::async_runtime::spawn(async move {
        crate::supervise::blocking_logged("[cards] 刷新衍生卡关系", move || {
            let http = related_stores.http();
            let changed = related_stores.refresh_related(http.as_ref(), &related_file);
            if changed {
                crate::store_tasks::push_cards_snapshot(&related_app);
            }
            crate::bus::broadcast(&related_app);
        })
        .await;
    });

    // 3. 竞技场：挂起的开局码重投 + 稀有度折叠补做
    stores.retry_pending_arena_decks();

    // 4. 本地 meta 重载 + 版本号
    stores.reload_local_meta();
    crate::bus::broadcast(&app);
    // 本次下载失败：卡库只在成功装上新表时清 `error`（`mark_loaded`），强制下载失败时写上类别与原文
    let failed = stores.cards_db_vm().error;
    refresh_failed_reply(failed.as_ref())
}

/// `refresh-cards` 的回包：本次强制下载没留下错误 → 成功（线上 `null`）；否则失败信封
/// `{ ok: false, error: "download", reason: <短因> }`，短因与状态行同一个 `status_page::err_text`。
fn refresh_failed_reply(error: Option<&hm_contract::types::HostErrorVM>) -> IpcReply<()> {
    match error {
        None => IpcReply::Data(()),
        Some(err) => IpcReply::Failed(
            hm_contract::ipc::IpcResult::failure(IpcErrorCode::Download)
                .with_reason(hm_domain::status_page::err_text(err)),
        ),
    }
}

/// 通道 `get-card-details`：本地卡面详情；图片由 `card-art` 独立回源（`premium` 只校验，回包不带品质图 URL）。
///
/// 回包是契约 `CardDetailVM`，线上键序 `{ querySide?, assemble?, dynamicParts?, card, parents, related, dynamic }`：
/// `card` / `dynamic` 查不到时为 `null`（恒写出）；`parents` / `related` 是静态母卡 / 衍生物（`static_relations`）；
/// `querySide` 是 tracker 接受的查询阵营（上下文格式不对或被拒时缺省；接受了但这张牌没有对局结果也照样给），
/// `assemble` / `dynamicParts` 来自引擎按 `context` 的解析，缺省不占位。
/// 卡 id 为空时整条回 `null`。
#[tauri::command]
pub async fn get_card_details(
    app: AppHandle,
    window: Window,
    card_id: Option<Value>,
    premium: Option<Value>,
    context: Option<Value>,
    opponent_row: Option<bool>,
    counter_id: Option<Value>,
) -> Result<IpcReply<Option<CardDetailVM>>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-card-details") {
        return Ok(IpcReply::Failed(denied));
    }
    let counter = counter_id.as_ref().and_then(|v| match v {
        Value::String(s) => hm_contract::counters::SpecialCounterId::from_key(s),
        Value::Bool(true) => Some(hm_contract::counters::SpecialCounterId::Excavate),
        _ => None,
    });
    if let Some(counter) = counter {
        let Some(query) = validate::parse_card_query_context(context.as_ref()) else {
            return Ok(IpcReply::Data(None));
        };
        let detail = app
            .state::<AppContext>()
            .engine()
            .counter_preview_async(counter, query)
            .await;
        return Ok(IpcReply::Data(detail));
    }
    let id = validate::parse_card_id(card_id.as_ref());
    let _premium = validate::parse_premium(premium.as_ref());
    if id.is_empty() {
        return Ok(IpcReply::Data(None));
    }
    let ctx = app.state::<AppContext>();
    let is_opp_row = opponent_row == Some(true);
    let has_opp_entity = validate::parse_card_query_context(context.as_ref())
        .is_some_and(|q| q.side == hm_contract::types::MatchSide::Opp && q.entity_id.is_some());
    let resolved = resolve_card_context(ctx.engine(), &id, context.as_ref(), is_opp_row).await;
    // 卡库关系投影仍在阻塞池；等待引擎队列只占一个挂起的 async future。
    crate::ipc::blocking(app, move |app| {
        let stores = app.state::<AppContext>().stores();
        IpcReply::Data(Some(stores.with_cards(|db| {
            card_detail_with_row(db, &id, resolved, is_opp_row || !has_opp_entity)
        })))
    })
    .await
}

/// 解析查询上下文、交给引擎解析对局关联（与命令分开，便于用真引擎宿主测试）。
async fn resolve_card_context(
    engine: &crate::engine_host::EngineHost,
    id: &str,
    context: Option<&Value>,
    opponent_row: bool,
) -> CardRelatedContext {
    let context = validate::parse_card_query_context(context);
    engine
        .card_related_async(id.to_owned(), context, opponent_row)
        .await
}

/// 组装卡面详情：卡面与静态关系取本地卡库，对局相关的几项（含 tracker 接受的查询阵营）照搬引擎的解析结果。
///
/// 全字段解构 [`CardRelatedContext`] 并显式构造 [`CardDetailVM`]（不写 `..`），
/// 任一侧新增字段时由编译器强制检查映射关系（见 AR-08）。
#[cfg(test)]
fn card_detail(
    db: &hm_data::cards::CardsDb,
    id: &str,
    resolved: CardRelatedContext,
) -> CardDetailVM {
    card_detail_with_row(db, id, resolved, false)
}

fn card_detail_with_row(
    db: &hm_data::cards::CardsDb,
    id: &str,
    mut resolved: CardRelatedContext,
    opponent_row: bool,
) -> CardDetailVM {
    if resolved.suppress_creator_relations {
        resolved.assemble = None;
        if !resolved.entity_pool_confirmed {
            resolved.dynamic = None;
        }
        resolved.dynamic_parts = None;
        resolved.condition = None;
        resolved.condition_note = None;
    }
    let (parents, related) = static_relations(db, id, &resolved);
    let (outcome_groups, related_groups) =
        hm_core::tracker::card_details::build_detail_groups(id, &related, &resolved, opponent_row);
    let card = db.get_by_printing(id).map(|c| c.to_lite());
    let CardRelatedContext {
        suppress_creator_relations,
        entity_pool_confirmed: _,
        suppress_static_tokens: _,
        suppressed_token_ids: _,
        parent_scope: _,
        effect_id: _,
        query_side,
        assemble,
        assembled_donors: _,
        dynamic,
        dynamic_parts,
        observed_choices,
        played_choice,
        followup_discovers,
        next_hand_form,
        discover_selected: _,
        discover_shuffled: _,
        earlier_discover_selected: _,
        earlier_discover_shuffled: _,
        played_summons: _,
        earlier_play_summons: _,
        played_equips: _,
        earlier_play_equips: _,
        summoned_for_us: _,
        equipped_for_us: _,
        earlier_summoned_for_us: _,
        earlier_equipped_for_us: _,
        given_to_us: _,
        earlier_given_to_us: _,
        later_summons: _,
        deck_casts: _,
        earlier_deck_casts: _,
        deck_cast_summons: _,
        earlier_deck_cast_summons: _,
        triggered_deck_casts: _,
        played_reveals: _,
        earlier_play_reveals: _,
        location_reveals: _,
        trigger_gifts: _,
        trigger_reveals: _,
        condition,
        condition_note,
        highlight_ids: _,
        assembled_carrier_id: _,
        highlight,
        suppress_drawpool_synergy,
    } = resolved;
    let highlight = highlight.filter(|highlight| {
        !suppress_creator_relations
            && match query_side {
                Some(hm_contract::types::MatchSide::Me) => true,
                Some(hm_contract::types::MatchSide::Opp) => highlight.scoped_only,
                None => false,
            }
    });
    let suppress_drawpool_synergy =
        suppress_drawpool_synergy && !suppress_creator_relations && query_side.is_some();
    CardDetailVM {
        assemble,
        dynamic_parts,
        outcome_groups,
        related_groups,
        observed_choices,
        played_choice,
        followup_discovers,
        next_hand_form,
        query_side,
        card,
        parents,
        related,
        dynamic,
        condition,
        condition_note,
        highlight,
        suppress_drawpool_synergy,
    }
}

/// 静态母卡 / 衍生物。母卡恒按所查的卡 `id` 取；衍生物也按 `id`，例外三种：引擎已给出完全替代的动态形态
/// （`suppress_static_tokens`）时留空；引擎确认的效果来源 `effect_id` 是另一张卡（拼装牌的静态半段）时
/// 换成那张卡的；拼装牌的静态半段未确认（`effect_id` 为 `None` 且带分半结果）时留空，印刷卡的衍生物说明不了
/// 它的效果。其余 `effect_id` 为 `None` 的情形（引擎不可用、上下文被拒）只是没有对局信息，照印刷卡给。
fn static_relations(
    db: &hm_data::cards::CardsDb,
    id: &str,
    resolved: &CardRelatedContext,
) -> (Vec<CardLiteVM>, Vec<CardLiteVM>) {
    if resolved.suppress_creator_relations {
        return (Vec::new(), Vec::new());
    }
    let groups = db.related_groups_in(id, resolved.parent_scope);
    let mut tokens = if resolved.suppress_static_tokens {
        Vec::new()
    } else {
        match resolved.effect_id.as_deref() {
            Some(effect) if effect != id => db
                .related_groups_in(effect, resolved.parent_scope)
                .tokens
                .into_iter()
                .filter(|t| groups.parents.iter().all(|p| p.id != t.id))
                .collect(),
            None if resolved.dynamic_parts.is_some() => Vec::new(),
            _ => groups.tokens,
        }
    };
    if !resolved.suppressed_token_ids.is_empty() {
        tokens.retain(|card| !resolved.suppressed_token_ids.contains(&card.id));
    }
    if let Some(selected) = &resolved.played_choice {
        tokens.retain(|card| card.id != selected.card_id);
    }
    (lite_list(&groups.parents), lite_list(&tokens))
}

fn lite_list(cards: &[hm_core::cards_db::CardData]) -> Vec<CardLiteVM> {
    cards
        .iter()
        .map(hm_core::cards_db::CardData::to_lite)
        .collect()
}

/// 卡牌详情基础载荷（契约 `CardDetailVM`）：填卡面、静态关系、品质图与 `dynamic`，`querySide` / `assemble` /
/// `dynamicParts` / `condition` 由调用方补。`dynamic` 来自对局态（`Tracker::card_related_context`）；`card` / `dynamic` 为 `None`
/// 时写出 `null`，其余可选字段为 `None` 时不写。
#[cfg(test)]
fn details_payload(
    card: Option<CardLiteVM>,
    parents: Vec<CardLiteVM>,
    related: Vec<CardLiteVM>,
    dynamic: Option<hm_contract::types::DynamicRelatedVM>,
) -> CardDetailVM {
    CardDetailVM {
        assemble: None,
        dynamic_parts: None,
        outcome_groups: Vec::new(),
        related_groups: Vec::new(),
        observed_choices: None,
        played_choice: None,
        followup_discovers: Vec::new(),
        next_hand_form: None,
        query_side: None,
        card,
        parents,
        related,
        dynamic,
        condition: None,
        condition_note: None,
        highlight: None,
        suppress_drawpool_synergy: false,
    }
}

/// 通道 `toggle-secret`：悬浮层点掉 / 点亮一条奥秘（无返回值，线上 `null`）。
#[tauri::command]
pub async fn toggle_secret(
    app: AppHandle,
    window: Window,
    card_id: Option<Value>,
) -> Result<IpcReply<()>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "toggle-secret") {
        return Ok(IpcReply::Failed(denied));
    }
    let id = validate::parse_card_id(card_id.as_ref());
    if !id.is_empty() {
        let ctx = app.state::<AppContext>();
        ctx.engine().toggle_secret_async(id).await;
        crate::bus::broadcast(&app);
    }
    Ok(IpcReply::Data(()))
}

/// 通道 `search-cards`：组卡器搜索。
///
/// 上限固定 80 条；`format === 2`（标准）由卡库在结果截断前筛选系列。
#[tauri::command]
pub async fn search_cards(
    app: AppHandle,
    window: Window,
    query: Option<Value>,
) -> Result<IpcReply<SearchCardsReply>, ()> {
    crate::ipc::blocking(app, move |app| {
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
pub(crate) fn search_payload(
    stores: &crate::stores::Stores,
    q: &validate::CardSearchQuery,
) -> SearchCardsReply {
    // 两个字符以下且没选职业时不搜（否则整库扫描）
    if q.dbf_ids.is_none() && q.query.chars().count() < 2 && q.card_class.is_none() {
        return SearchCardsReply::default();
    }
    let filter = hm_data::cards::db::SearchFilter {
        card_class: q.card_class.clone(),
        rarity: q.rarity.clone(),
        card_type: q.card_type.clone(),
        cost: q.cost.clone(),
        standard_only: q.format == hm_contract::deck_rules::BUILDER_FORMAT_STANDARD,
        wild_only: q.format == hm_contract::deck_rules::BUILDER_FORMAT_WILD,
        sideboard_owner: q.sideboard_owner,
    };
    let (rows, truncated) = stores.with_cards(|db| {
        let (hits, truncated) = if let Some(ids) = &q.dbf_ids {
            (
                ids.iter().filter_map(|id| db.get_by_dbf(*id)).collect(),
                false,
            )
        } else {
            let mut hits = db.search_collectible(&q.query, SEARCH_CARDS_LIMIT + 1, &filter);
            let truncated = hits.len() > SEARCH_CARDS_LIMIT;
            hits.truncate(SEARCH_CARDS_LIMIT);
            (hits, truncated)
        };
        let rows = hits
            .into_iter()
            .map(|c| search_card_row(db, c))
            .collect::<Vec<_>>();
        (rows, truncated)
    });
    // 形状由契约类型 `hm_contract::ipc::SearchCardsReply` 定义。
    SearchCardsReply {
        cards: rows,
        truncated,
    }
}

/// 搜索命中的线上投影；无有效编号时不把占位值写成 `dbfId`。
fn search_card_row(db: &hm_data::cards::CardsDb, c: &hm_core::cards_db::CardData) -> SearchCardRow {
    SearchCardRow {
        construction: db.construction_of(c.dbf_id),
        rune_cost: {
            let r = c.rune_cost.unwrap_or_default();
            hm_contract::types::DeckRunes {
                blood: r.blood,
                frost: r.frost,
                unholy: r.unholy,
            }
        },
        deck_eligible: c.is_deck_eligible(),
        standard_legal: db.standard_legality(c.set.as_deref()),
        card_id: c.id.clone(),
        name: c.name.clone(),
        cost: c.cost,
        dbf_id: (c.dbf_id > 0).then_some(c.dbf_id),
        rarity: c.rarity.clone(),
        card_class: c.card_class.clone(),
        card_type: c.card_type.clone(),
        // 多职业牌带上全部职业，组卡器判职业冲突与搜卡命中同口径
        classes: c.classes.clone().filter(|v| !v.is_empty()),
    }
}

/// 通道 `hero-dbf-for-class`：职业 → 默认英雄 dbfId。
///
/// 三个错误码是自定义的（不走 errno 映射）：`noClass` / `cardsUnavailable` / `heroMissing`。
#[tauri::command]
pub async fn hero_dbf_for_class(
    app: AppHandle,
    window: Window,
    card_class: Option<Value>,
) -> Result<HeroDbfReply, ()> {
    crate::ipc::blocking(app, move |app| {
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

/// `{ ok: false, error: <码> }`（`HeroDbfReply` 的失败形状，与 `IpcResult::failure` 同字节）。
fn hero_dbf_failed(code: IpcErrorCode) -> HeroDbfReply {
    hm_contract::ipc::IpcResult::failure(code).into()
}

/// `hero-dbf-for-class` 的业务体。
pub(crate) fn hero_dbf_payload(stores: &crate::stores::Stores, klass: &str) -> HeroDbfReply {
    if klass.is_empty() {
        return hero_dbf_failed(IpcErrorCode::NoClass);
    }
    let cards = stores.cards_db_vm();
    let unavailable = cards.status != hm_contract::types::CardsDbStatus::Ready && cards.count == 0;
    if unavailable {
        return hero_dbf_failed(IpcErrorCode::CardsUnavailable);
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
        None => hero_dbf_failed(IpcErrorCode::HeroMissing),
    }
}

/// 通道 `get-deck-stats`：某套卡组的本地表现（只按活动集，不受战绩页筛选影响）。
#[tauri::command]
pub async fn get_deck_stats(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<DeckStatsReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        get_deck_stats_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

/// 回包是契约类型 `IpcReply<DeckStatsReply>`（成功 `{ ok: true, error: null, stats }`，
/// 失败使用 `badData` / `forbidden` 信封）。
fn get_deck_stats_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<DeckStatsReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-deck-stats") {
        return IpcReply::Failed(denied);
    }
    let q = validate::parse_deck_stats_query(payload.as_ref());
    if q.deck_code.is_empty() {
        return IpcReply::failed(IpcErrorCode::BadData);
    }
    let stats = ctx
        .stores()
        .matches()
        .deck_stats(&q.deck_code, q.deck_name.as_deref());
    IpcReply::Data(DeckStatsReply::of(stats))
}

/// 可见卡组批量取战绩：一次 IPC / 一次 matches 锁，结果按输入顺序返回。
#[tauri::command]
pub async fn get_deck_stats_batch(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<DeckStatsBatchReply>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-deck-stats-batch") {
        return Ok(IpcReply::Failed(denied));
    }
    let Some(queries) = validate::parse_deck_stats_batch_query(payload.as_ref()) else {
        return Ok(IpcReply::failed(IpcErrorCode::BadData));
    };
    crate::ipc::blocking(app, move |app| {
        let pairs: Vec<_> = queries
            .iter()
            .map(|q| (q.deck_code.as_str(), q.deck_name.as_deref()))
            .collect();
        let stats = app
            .state::<AppContext>()
            .stores()
            .matches()
            .deck_stats_batch(&pairs);
        IpcReply::Data(DeckStatsBatchReply::of(stats))
    })
    .await
}

/// `card-art:` 协议处理器（**异步**版）：读盘放进 `spawn_blocking`，webview / UI 线程只负责转交。
///
/// 本处理器从 `AppContext` 取得存储；协议业务体 [`crate::card_art::respond`] 通过
/// [`crate::card_art::ArtSink`] 访问存储，不引用 context / stores。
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
    tauri::async_runtime::spawn(respond_after_blocking(
        move || crate::card_art::respond(stores.as_ref(), &path),
        move |response| responder.respond(response),
    ));
}

/// 在阻塞池算出协议回包再交给 `respond`；`compute` panic 或任务被取消时回 500——响应器不能被丢下，
/// 否则 webview 里这次请求永远没有回包。
async fn respond_after_blocking(
    compute: impl FnOnce() -> tauri::http::Response<Vec<u8>> + Send + 'static,
    respond: impl FnOnce(tauri::http::Response<Vec<u8>>),
) {
    let response = crate::supervise::blocking_logged("[card-art] 协议请求", compute)
        .await
        .unwrap_or_else(|| {
            crate::card_art::error_response(tauri::http::StatusCode::INTERNAL_SERVER_ERROR)
        });
    respond(response);
}

#[cfg(test)]
mod tests {
    use super::{details_payload, hero_dbf_payload};
    use crate::stores::{test_load_cards, test_stores, Stores};
    use hm_contract::ipc::{IpcErrorCode, IpcReply, SearchCardsReply};
    use hm_contract::types::{
        CardDetailVM, CardLiteVM, DynamicRelatedKind, DynamicRelatedVM, MatchSide,
    };
    use hm_core::tracker::card_details::CardRelatedContext;
    use hm_domain::ipc_validate as validate;
    use serde_json::json;

    /// 回包的线上形状（命令经 Tauri 序列化出去的就是它）。
    fn wire<T: serde::Serialize>(x: &T) -> serde_json::Value {
        serde_json::to_value(x).expect("序列化")
    }

    /// `search-cards` 的线上形状（回包类型化后照旧按 JSON 断言）。
    fn search_payload(s: &Stores, q: &validate::CardSearchQuery) -> serde_json::Value {
        wire(&super::search_payload(s, q))
    }

    /// 一小撮卡：火球术（法师）、中立随从、基础法师英雄与可收藏英雄卡。
    fn fixture() -> serde_json::Value {
        json!([
            { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "type": "SPELL",
              "rarity": "FREE", "cardClass": "MAGE", "set": "CORE", "collectible": true },
            { "id": "CS2_213", "dbfId": 1007, "name": "狂奔科多兽", "cost": 5, "type": "MINION",
              "rarity": "COMMON", "cardClass": "NEUTRAL", "set": "LEGACY", "collectible": true,
              "attack": 3, "health": 5 },
            { "id": "HERO_08", "dbfId": 637, "name": "吉安娜·普罗德摩尔", "cost": 0,
              "type": "HERO", "cardClass": "MAGE", "set": "HERO_SKINS", "collectible": true },
            { "id": "ICC_833", "dbfId": 43419, "name": "冰霜女巫吉安娜", "cost": 9,
              "type": "HERO", "rarity": "LEGENDARY", "cardClass": "MAGE", "set": "ICECROWN", "collectible": true }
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
        let facts = search_payload(
            &s,
            &validate::parse_card_search(Some(&json!({
                "dbfIds":[637,315,315,999999],"cardClass":"ROGUE","query":"不会命中"
            }))),
        );
        assert_eq!(facts["cards"].as_array().unwrap().len(), 2);
        assert_eq!(facts["cards"][0]["dbfId"], 315);
        assert_eq!(
            facts["cards"][1]["deckEligible"], false,
            "事实重取也返回不可构筑卡的真实状态"
        );
    }

    /// 宿主通过 `truncated` 明确告知是否截断；渲染层无需复制搜索上限并按条数猜测。
    #[test]
    fn search_reports_truncation_explicitly() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        let mut many: Vec<serde_json::Value> = (0..=super::SEARCH_CARDS_LIMIT)
            .map(|i| {
                json!({ "id": format!("TST_{i:03}"), "dbfId": 90_000 + i, "name": format!("测试卡{i}"),
                        "cost": 1, "type": "MINION", "rarity": "COMMON", "cardClass": "NEUTRAL",
                        "set": "CORE", "collectible": true })
            })
            .collect();
        test_load_cards(&s, &serde_json::Value::Array(many.clone()));
        let hit = search_payload(&s, &validate::parse_card_search(Some(&json!("测试"))));
        assert_eq!(hit["truncated"], json!(true), "多于上限的结果要标截断");
        assert_eq!(
            hit["cards"].as_array().map(Vec::len),
            Some(super::SEARCH_CARDS_LIMIT)
        );
        let exact = search_payload(&s, &validate::parse_card_search(Some(&json!("测试卡7"))));
        assert_eq!(exact["truncated"], json!(false), "没到上限不算截断");
        // 低费狂野结果排在所有标准结果前，也不能占用标准搜索的 80 条配额。
        many.extend((0..=super::SEARCH_CARDS_LIMIT).map(|i| {
            json!({
                "id": format!("OLD_{i:03}"), "dbfId": 91_000 + i, "name": format!("测试卡7旧{i}"),
                "cost": 0, "type": "MINION", "rarity": "COMMON", "cardClass": "NEUTRAL",
                "set": "GVG", "collectible": true
            })
        }));
        test_load_cards(&s, &serde_json::Value::Array(many));
        let standard = search_payload(
            &s,
            &validate::parse_card_search(Some(&json!({ "query": "测试", "format": 2 }))),
        );
        assert_eq!(
            standard["cards"].as_array().map(Vec::len),
            Some(super::SEARCH_CARDS_LIMIT)
        );
        assert_eq!(standard["truncated"], json!(true));
        let standard_exact = search_payload(
            &s,
            &validate::parse_card_search(Some(&json!({ "query": "测试卡7", "format": 2 }))),
        );
        assert_eq!(standard_exact, exact, "截断标记只计算符合格式的结果");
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
        // 法师 + 中立都算法师可用；可收藏英雄卡进入浏览，基础英雄不进入。
        assert!(ids.contains(&"CS2_029"));
        assert!(ids.contains(&"CS2_213"));
        assert!(!ids.contains(&"HERO_08"));
        assert!(ids.contains(&"ICC_833"));
        let by_name = search_payload(&s, &validate::parse_card_search(Some(&json!("冰霜女巫"))));
        assert_eq!(by_name["cards"][0]["cardId"], json!("ICC_833"));
    }

    /// 双职业牌按卡库 `classes` 搜得到，回包也带上全部职业；组卡器规则
    /// （`deck_rules::draft_problems`）据此不报职业冲突。单职业牌不带 `classes`，线上字节不变
    /// （见 `hero_dbf_and_search_replies_keep_the_wire_bytes`）。
    #[test]
    fn search_rows_carry_multi_class_for_the_builder_rules() {
        use hm_contract::deck_rules::{draft_problems, DraftCard, DraftProblem};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "TST_DUAL", "dbfId": 900, "name": "错配化石", "cost": 2, "type": "SPELL",
                  "rarity": "COMMON", "cardClass": "HUNTER", "classes": ["DEATHKNIGHT", "HUNTER"],
                  "set": "CORE", "collectible": true, "runeCost": { "blood": 2 } },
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
        assert!(dual.deck_eligible);
        assert_eq!(dual.rune_cost.blood, 2);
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

    /// 无编号的牌不进入搜索索引；线上投影也不能把 0 写成有效编号。
    #[test]
    fn search_rows_without_dbf_omit_the_id() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        test_load_cards(
            &s,
            &json!([
                { "id": "TST_NODBF", "dbfId": 0, "name": "无编号测试牌", "cost": 1, "type": "SPELL",
                  "rarity": "COMMON", "cardClass": "NEUTRAL", "set": "CORE", "collectible": true },
                { "id": "CS2_029", "dbfId": 315, "name": "火球术", "cost": 4, "type": "SPELL",
                  "rarity": "FREE", "cardClass": "MAGE", "set": "CORE", "collectible": true }
            ]),
        );
        let none = search_payload(&s, &validate::parse_card_search(Some(&json!("无编号"))));
        let rows = none["cards"].as_array().expect("数组");
        assert!(rows.is_empty(), "无编号的牌不进入搜索索引：{none}");
        let projected = s.with_cards(|db| {
            let card = db.get("TST_NODBF").expect("夹具已加载，只有搜索索引排除它");
            wire(&super::search_card_row(db, card))
        });
        assert_eq!(projected["cardId"], json!("TST_NODBF"));
        assert!(
            projected.get("dbfId").is_none(),
            "没有 dbfId 的牌不写 0：{projected}"
        );
        let fireball = search_payload(&s, &validate::parse_card_search(Some(&json!("火球"))));
        assert_eq!(fireball["cards"][0]["dbfId"], json!(315));
    }

    #[test]
    fn hero_dbf_error_codes_are_the_custom_three() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        // 空职业
        assert_eq!(
            wire(&hero_dbf_payload(&s, "")),
            json!({"ok": false, "error": "noClass"})
        );
        // 卡库未就绪
        assert_eq!(
            wire(&hero_dbf_payload(&s, "MAGE")),
            json!({"ok": false, "error": "cardsUnavailable"})
        );
        test_load_cards(&s, &fixture());
        let ok = wire(&hero_dbf_payload(&s, "MAGE"));
        assert_eq!(ok["ok"], json!(true));
        assert_eq!(ok["dbfId"], json!(637));
        assert_eq!(ok["error"], json!(null));
        // 有卡库但没有这个职业的基础英雄
        assert_eq!(
            wire(&hero_dbf_payload(&s, "PRIEST")),
            json!({"ok": false, "error": "heroMissing"})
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
        let back: hm_contract::ipc::HeroDbfReply = serde_json::from_str(&text).expect("读回");
        assert_eq!(back, ok);
        let denied: hm_contract::ipc::HeroDbfReply =
            hm_contract::ipc::IpcResult::failure(IpcErrorCode::Forbidden).into();
        assert_eq!(
            serde_json::to_string(&denied).expect("序列化"),
            r#"{"ok":false,"error":"forbidden"}"#
        );

        let hit = super::search_payload(&s, &validate::parse_card_search(Some(&json!("火球"))));
        let reply = IpcReply::Data(hit);
        let text = serde_json::to_string(&reply).expect("序列化");
        assert_eq!(
            text,
            r#"{"cards":[{"construction":{"copyOfCardIds":[68208,68326,69501]},"runeCost":{"blood":0,"frost":0,"unholy":0},"deckEligible":true,"cardId":"CS2_029","name":"火球术","cost":4,"dbfId":315,"rarity":"FREE","cardClass":"MAGE","type":"SPELL"}],"truncated":false}"#
        );
        let back: IpcReply<SearchCardsReply> = serde_json::from_str(&text).expect("读回");
        assert_eq!(back, reply);
    }

    /// 缺省字段不占位：品质图已由 `card-art` 协议独立回源，回包不带旧图片键；`card` / `dynamic` 缺省时恒写出
    /// `null`（键序 `card, parents, related, dynamic`）。
    #[test]
    fn details_payload_omits_absent_images() {
        let fireball = CardLiteVM {
            card_id: "CS2_029".into(),
            ..CardLiteVM::default()
        };
        let plain_typed = details_payload(Some(fireball), vec![], vec![], None);
        let plain = wire(&plain_typed);
        assert!(plain.get("goldImage").is_none());
        assert!(plain.get("premiumImage").is_none());
        // 不在对局中时 `dynamic` 为 null，但键必须在。
        assert_eq!(plain["dynamic"], json!(null));
        assert_eq!(plain["parents"], json!([]));
        assert_eq!(
            serde_json::to_string(&plain_typed).expect("序列化"),
            r#"{"card":{"cardId":"CS2_029","name":"","cost":0},"parents":[],"related":[],"dynamic":null}"#
        );
        let side_typed = details_payload(
            None,
            vec![],
            vec![],
            Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Sideboard,
                ..DynamicRelatedVM::default()
            }),
        );
        let side = wire(&side_typed);
        assert_eq!(side["card"], json!(null));
        assert_eq!(side["dynamic"]["kind"], json!("sideboard"));
        let keys: Vec<&str> = side
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys, ["card", "parents", "related", "dynamic"]);
        // 回包 `IpcReply<Option<CardDetailVM>>`：空卡 id 是 `null`，有卡时读回不变
        let none: IpcReply<Option<CardDetailVM>> = IpcReply::Data(None);
        assert_eq!(serde_json::to_string(&none).expect("序列化"), "null");
        let reply = IpcReply::Data(Some(side_typed));
        let back: IpcReply<Option<CardDetailVM>> =
            serde_json::from_value(wire(&reply)).expect("读回");
        assert_eq!(back, reply);
    }

    /// 卡组战绩只按活动集；没有卡组码时回 `badData`。
    #[test]
    fn deck_stats_scope_is_active_only() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        let stats = s.with_matches(|m| m.deck_stats("AAECAQcGkAI=", None));
        assert_eq!(stats.scope, "active");
        assert_eq!(stats.total, 0);
        let q = validate::parse_deck_stats_query(Some(&json!("")));
        assert!(q.deck_code.is_empty(), "空码 → 命令回 badData");
    }

    /// `refresh-cards` 本次强制下载失败 → 失败信封带宿主短因（与状态行 `cards.error{err}` 同一个
    /// `err_text`）；没有错误 → 成功 `null`，线上字节与旧版相同。
    #[test]
    fn refresh_reply_carries_the_short_reason_of_a_failed_download() {
        use hm_contract::presentation::UiText;
        use hm_contract::types::{ErrKind, HostErrorVM};
        let err = |kind: ErrKind, detail: &str| HostErrorVM {
            kind,
            detail: detail.into(),
        };
        assert_eq!(wire(&super::refresh_failed_reply(None)), json!(null));
        let failed = super::refresh_failed_reply(Some(&err(
            ErrKind::Net,
            "network error: error sending request for url (https://api.hearthstonejson.com/v1/latest/zhCN/cards.json)",
        )));
        assert_eq!(
            wire(&failed),
            json!({ "ok": false, "error": "download", "reason": { "key": "err.kind.net" } })
        );
        // 判不出类别、也不像系统错误串的原文（短码）原样作短因
        match super::refresh_failed_reply(Some(&err(ErrKind::Other, "HTTP 503"))) {
            IpcReply::Failed(f) => assert_eq!(f.reason.as_deref(), Some(&UiText::raw("HTTP 503"))),
            IpcReply::Data(()) => panic!("有错误应回失败信封"),
        }
        // 像系统错误串（Windows 路径）但判不出类别 → 通用「发生错误」
        match super::refresh_failed_reply(Some(&err(
            ErrKind::Other,
            "weird failure at C:\\cards\\x.json",
        ))) {
            IpcReply::Failed(f) => {
                assert_eq!(f.reason.as_deref(), Some(&UiText::key("err.kind.other")));
            }
            IpcReply::Data(()) => panic!("有错误应回失败信封"),
        }
    }

    /// 静态关系夹具：`TST_700` 由 `TST_710` 生成（官网 `childIds`），自己按命名约定生成 `TST_700t`；
    /// `TST_720` 生成 `TST_720t`，也生成 `TST_710`。
    fn related_stores(dir: &std::path::Path) -> std::sync::Arc<Stores> {
        let s = test_stores(dir);
        test_load_cards(
            &s,
            &json!([
                { "id": "TST_700", "dbfId": 990_700, "name": "母卡", "cost": 3, "type": "MINION",
                  "set": "CORE", "collectible": true },
                { "id": "TST_700t", "dbfId": 990_701, "name": "衍生物", "cost": 1, "type": "MINION",
                  "set": "CORE" },
                { "id": "TST_710", "dbfId": 990_710, "name": "生成者", "cost": 5, "type": "SPELL",
                  "set": "CORE", "collectible": true },
                { "id": "TST_720", "dbfId": 990_720, "name": "半段来源", "cost": 2, "type": "MINION",
                  "set": "CORE", "collectible": true },
                { "id": "TST_720t", "dbfId": 990_721, "name": "半段衍生物", "cost": 1,
                  "type": "MINION", "set": "CORE" }
            ]),
        );
        s.with_cards_mut(|db| {
            db.set_related(hm_data::cards::related::RelatedData {
                children: indexmap::IndexMap::from([
                    ("990710".to_string(), vec![990_700]),
                    ("990720".to_string(), vec![990_710]),
                ]),
                parents: indexmap::IndexMap::from([("990700".to_string(), 990_710)]),
                construction: None,
            });
        });
        s
    }

    fn ids(cards: &[CardLiteVM]) -> Vec<&str> {
        cards.iter().map(|c| c.card_id.as_str()).collect()
    }

    #[test]
    fn details_resolve_the_current_core_printing_spelling() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        for (name, option) in [("乌鸦神像", "冲破束缚"), ("Raven Idol", "Break Free")] {
            test_load_cards(
                &stores,
                &json!([
                    { "id": "Core_LOE_115", "dbfId": 113_109, "name": name, "cost": 1,
                      "type": "SPELL", "set": "CORE", "collectible": true },
                    { "id": "LOE_115", "dbfId": 13_335, "name": name, "cost": 1,
                      "type": "SPELL", "set": "LOE", "collectible": true },
                    { "id": "LOE_115a", "dbfId": 38_112, "name": option, "cost": 1,
                      "type": "SPELL", "set": "LOE" },
                ]),
            );
            stores.with_cards_mut(|db| {
                db.set_related(hm_data::cards::related::RelatedData {
                    children: indexmap::IndexMap::from([("113109".to_owned(), vec![38_112])]),
                    parents: indexmap::IndexMap::new(),
                    construction: None,
                });
            });
            stores.with_cards(|db| {
                let detail = |id| super::card_detail(db, id, CardRelatedContext::default());
                let current = detail("CORE_LOE_115");
                let card = current.card.expect("应读到当前核心印次");
                assert_eq!(
                    (card.card_id.as_str(), card.name.as_str(), card.cost),
                    ("Core_LOE_115", name, 1)
                );
                assert_eq!(ids(&current.related), ["LOE_115a"]);
                assert_eq!(detail("LOE_115").card.expect("原版").card_id, "LOE_115");
                assert!(detail("VAN_LOE_115").card.is_none());
            });
        }
    }

    /// 静态母卡 / 衍生物恒按所查的卡取，引擎的解析结果只能换掉衍生物（换进来的不与本卡的母卡重复）。
    /// `effect_id` 为 `None` 而没有分半结果（引擎不可用、上下文被拒）照印刷卡给，不再拿空串去查而把两组都清空；
    /// 拼装牌静态半段未确认时衍生物留空（未知），母卡照给。
    #[test]
    fn static_relations_follow_the_printed_card() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = related_stores(dir.path());
        let resolved = |effect_id: Option<&str>, assembled: bool| CardRelatedContext {
            effect_id: effect_id.map(str::to_owned),
            dynamic_parts: assembled.then(Vec::new),
            ..CardRelatedContext::default()
        };
        for (case, effect_id, assembled, related) in [
            ("引擎无信息", None, false, vec!["TST_700t"]),
            ("效果即本卡", Some("TST_700"), false, vec!["TST_700t"]),
            ("印刷的拼装组件", Some("TST_700"), true, vec!["TST_700t"]),
            (
                "静态半段是另一张卡",
                Some("TST_720"),
                true,
                vec!["TST_720t"],
            ),
            ("静态半段未确认", None, true, vec![]),
        ] {
            let detail = s
                .with_cards(|db| super::card_detail(db, "TST_700", resolved(effect_id, assembled)));
            assert_eq!(
                detail.card.as_ref().map(|c| c.card_id.as_str()),
                Some("TST_700"),
                "{case}"
            );
            assert_eq!(ids(&detail.parents), ["TST_710"], "{case}");
            assert_eq!(ids(&detail.related), related, "{case}");
        }
        let half = s.with_cards(|db| db.related_groups("TST_720"));
        assert_eq!(
            ids(&super::lite_list(&half.tokens)),
            ["TST_720t", "TST_710"]
        );
    }

    /// 引擎解析出的对局部分原样进回包：`dynamic` / `assemble` / `dynamicParts` / `querySide` 照搬。
    #[test]
    fn card_detail_carries_the_engine_resolution() {
        use hm_contract::types::{AssembleComponentVM, CardDynamicPartVM};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = related_stores(dir.path());
        let part = CardDynamicPartVM {
            half: 2,
            ..CardDynamicPartVM::default()
        };
        let resolved = CardRelatedContext {
            assemble: Some(AssembleComponentVM::default()),
            dynamic: Some(DynamicRelatedVM {
                kind: DynamicRelatedKind::Sideboard,
                ..DynamicRelatedVM::default()
            }),
            dynamic_parts: Some(vec![part.clone()]),
            query_side: Some(MatchSide::Opp),
            ..CardRelatedContext::default()
        };
        let detail = s.with_cards(|db| super::card_detail(db, "TST_700", resolved));
        assert_eq!(detail.query_side, Some(MatchSide::Opp));
        assert_eq!(detail.assemble, Some(AssembleComponentVM::default()));
        assert_eq!(detail.dynamic_parts, Some(vec![part]));
        assert_eq!(
            detail.dynamic.map(|d| d.kind),
            Some(DynamicRelatedKind::Sideboard)
        );
        let bare =
            s.with_cards(|db| super::card_detail(db, "TST_700", CardRelatedContext::default()));
        let body = wire(&IpcReply::Data(Some(bare)));
        let keys: Vec<&str> = body
            .as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(
            keys,
            ["relatedGroups", "card", "parents", "related", "dynamic"],
            "{body}"
        );
    }

    #[test]
    fn live_excavation_replaces_only_the_printed_treasures() {
        let dir = tempfile::tempdir().unwrap();
        let stores = test_stores(dir.path());
        test_load_cards(
            &stores,
            &json!([
                {"id":"DEEP_009","dbfId":1,"name":"Excavator","cost":1,"type":"SPELL"},
                {"id":"DEEP_999t5","dbfId":2,"name":"Treasure","cost":4,"type":"MINION"},
                {"id":"TST_001t","dbfId":3,"name":"Other token","cost":1,"type":"MINION"}
            ]),
        );
        stores.with_cards_mut(|db| {
            db.set_related(hm_data::cards::related::RelatedData {
                children: indexmap::IndexMap::from([("1".to_owned(), vec![2, 3])]),
                ..Default::default()
            })
        });
        for live in [false, true] {
            let detail = stores.with_cards(|db| {
                super::card_detail(
                    db,
                    "DEEP_009",
                    CardRelatedContext {
                        suppressed_token_ids: if live {
                            vec!["DEEP_999t5".to_owned()]
                        } else {
                            Vec::new()
                        },
                        ..Default::default()
                    },
                )
            });
            assert!(detail.related.iter().any(|card| card.card_id == "TST_001t"));
            assert_eq!(
                detail
                    .related
                    .iter()
                    .any(|card| card.card_id == "DEEP_999t5"),
                !live
            );
        }
    }

    #[test]
    fn scoped_highlights_survive_both_accepted_sides_and_suppression_still_clears_them() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let stores = related_stores(dir.path());
        for side in [None, Some(MatchSide::Me), Some(MatchSide::Opp)] {
            for (suppress, scoped) in [(false, false), (false, true), (true, false), (true, true)] {
                let expected = !suppress
                    && (side == Some(MatchSide::Me) || side == Some(MatchSide::Opp) && scoped);
                let resolved = CardRelatedContext {
                    query_side: side,
                    suppress_creator_relations: suppress,
                    dynamic: Some(DynamicRelatedVM::default()),
                    dynamic_parts: Some(Vec::new()),
                    condition: Some(DynamicRelatedVM::default()),
                    highlight: Some(hm_contract::types::HighlightVM {
                        scoped_only: scoped,
                        ..Default::default()
                    }),
                    ..CardRelatedContext::default()
                };
                let detail = stores.with_cards(|db| super::card_detail(db, "TST_700", resolved));
                assert_eq!(detail.highlight.is_some(), expected);
                assert_eq!(detail.dynamic.is_some(), !suppress);
                assert_eq!(detail.dynamic_parts.is_some(), !suppress);
                assert_eq!(detail.condition.is_some(), !suppress);
                let body = wire(&IpcReply::Data(Some(detail)));
                assert_eq!(body.get("highlight").is_some(), expected);
            }
        }
    }

    #[test]
    fn confirmed_hand_pool_survives_suppression_of_creator_relations() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let stores = related_stores(dir.path());
        let pool = DynamicRelatedVM {
            cards: vec![CardLiteVM {
                card_id: "TST_700t".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let resolved = CardRelatedContext {
            query_side: Some(MatchSide::Opp),
            suppress_creator_relations: true,
            entity_pool_confirmed: true,
            dynamic: Some(pool.clone()),
            ..Default::default()
        };
        let detail = stores.with_cards(|db| super::card_detail(db, "TST_700", resolved));
        assert_eq!(detail.dynamic, Some(pool));
        assert!(detail.parents.is_empty() && detail.related.is_empty());
    }

    #[test]
    fn exact_hidden_creator_policy_clears_pools_but_keeps_the_card_face() {
        use hm_contract::types::{AssembleComponentVM, CardDynamicPartVM};
        let dir = tempfile::tempdir().expect("temporary directory");
        let s = related_stores(dir.path());
        let resolved = CardRelatedContext {
            suppress_creator_relations: true,
            effect_id: Some("TST_700".to_owned()),
            query_side: Some(MatchSide::Opp),
            assemble: Some(AssembleComponentVM::default()),
            dynamic: Some(DynamicRelatedVM::default()),
            dynamic_parts: Some(vec![CardDynamicPartVM::default()]),
            condition: Some(DynamicRelatedVM::default()),
            highlight: Some(hm_contract::types::HighlightVM::default()),
            ..CardRelatedContext::default()
        };
        let detail = s.with_cards(|db| super::card_detail(db, "TST_700", resolved));
        assert_eq!(
            detail.card.as_ref().map(|c| c.card_id.as_str()),
            Some("TST_700")
        );
        assert!(detail.parents.is_empty() && detail.related.is_empty());
        assert!(detail.assemble.is_none() && detail.dynamic.is_none());
        assert!(detail.dynamic_parts.is_none() && detail.condition.is_none());
        assert!(detail.highlight.is_none());
        assert_eq!(detail.query_side, Some(MatchSide::Opp));
        let body = wire(&IpcReply::Data(Some(detail)));
        assert!(body.get("suppressCreatorRelations").is_none());
        assert!(body.get("suppress_creator_relations").is_none());
        let normal =
            s.with_cards(|db| super::card_detail(db, "TST_700", CardRelatedContext::default()));
        assert_eq!(ids(&normal.parents), ["TST_710"]);
        assert_eq!(ids(&normal.related), ["TST_700t"]);
    }

    /// `querySide` 只看 tracker 的接受标记，不按有没有对局结果推断——被拒不回显；接受了，有没有对局结果都回显。
    #[test]
    fn query_side_follows_the_tracker_acceptance() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = related_stores(dir.path());
        let side_of = |resolved: CardRelatedContext| {
            s.with_cards(|db| super::card_detail(db, "TST_700", resolved))
                .query_side
        };
        let printed = || CardRelatedContext {
            effect_id: Some("TST_700".to_owned()),
            ..CardRelatedContext::default()
        };
        assert_eq!(side_of(printed()), None, "被拒");
        assert_eq!(
            side_of(CardRelatedContext {
                query_side: Some(MatchSide::Opp),
                dynamic: Some(DynamicRelatedVM::default()),
                ..printed()
            }),
            Some(MatchSide::Opp),
            "已接受、有对局结果"
        );
        assert_eq!(
            side_of(CardRelatedContext {
                query_side: Some(MatchSide::Opp),
                ..printed()
            }),
            Some(MatchSide::Opp),
            "已接受、没有对局结果"
        );
    }

    /// 宿主端到端：原样的 IPC 上下文经解析交给真引擎宿主，再投影成回包。引擎没装配、装配了但不在
    /// 对局中、对局中但上下文过期（`matchStartedAt` 不符）或实体对不上，动态部分都为空，静态母卡 / 衍生物照给，
    /// 也不回显阵营；格式不对的上下文不进引擎，也不回显阵营；对得上的上下文即使这张牌没有对局结果也回显阵营。
    #[test]
    fn card_details_survive_missing_engine_and_stale_context() {
        use crate::engine_host::EngineHost;
        use crate::test_support::{real_arena_log_head, test_engine};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = related_stores(dir.path());
        let ask = |host: &EngineHost, context: serde_json::Value| {
            let resolved = tauri::async_runtime::block_on(super::resolve_card_context(
                host,
                "TST_700",
                Some(&context),
                false,
            ));
            s.with_cards(|db| super::card_detail(db, "TST_700", resolved))
        };
        let static_kept = |detail: &CardDetailVM, case: &str| {
            assert_eq!(ids(&detail.parents), ["TST_710"], "{case}");
            assert_eq!(ids(&detail.related), ["TST_700t"], "{case}");
        };
        let stale_only = |detail: &CardDetailVM, case: &str| {
            static_kept(detail, case);
            assert!(detail.dynamic.is_none(), "{case}");
            assert!(detail.assemble.is_none(), "{case}");
            assert!(detail.dynamic_parts.is_none(), "{case}");
            assert_eq!(detail.query_side, None, "{case}：被拒的上下文不回显阵营");
        };

        let bare = EngineHost::new();
        stale_only(
            &ask(
                &bare,
                json!({ "side": "me", "matchStartedAt": 1_700_000_000_000_i64 }),
            ),
            "引擎未装配",
        );

        let host = EngineHost::new();
        host.install(test_engine());
        stale_only(
            &ask(
                &host,
                json!({ "side": "me", "matchStartedAt": 1_700_000_000_000_i64 }),
            ),
            "不在对局中",
        );
        host.with(|e| e.feed_power(&real_arena_log_head(400), false))
            .expect("已装配");
        let started = host
            .read(|e| e.tracker().game_vm().match_started_at)
            .expect("已装配")
            .expect("对局有开局时刻");
        stale_only(
            &ask(
                &host,
                json!({ "side": "me", "matchStartedAt": started + 1 }),
            ),
            "开局时刻不符",
        );
        stale_only(
            &ask(
                &host,
                json!({ "side": "me", "entityId": 9_999_999, "matchStartedAt": started }),
            ),
            "实体对不上",
        );

        let malformed = ask(&host, json!({ "side": "ME", "matchStartedAt": started }));
        static_kept(&malformed, "阵营大小写不对");
        assert_eq!(malformed.query_side, None, "格式不对的上下文不回显阵营");
        let accepted = ask(&host, json!({ "side": "opp", "matchStartedAt": started }));
        static_kept(&accepted, "上下文对得上");
        assert!(accepted.dynamic.is_none(), "夹具：这张牌没有对局结果");
        assert_eq!(accepted.query_side, Some(MatchSide::Opp));
    }

    #[test]
    fn card_detail_filters_arena_parents_in_standard_and_keeps_them_in_arena() {
        use hm_core::cards_db::RelatedParentScope;

        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        test_load_cards(
            &stores,
            &json!([
                { "id": "TIME_890", "dbfId": 120_060, "name": "圣者麦迪文", "cost": 10, "type": "MINION",
                  "set": "TIME_TRAVEL", "collectible": true },
                { "id": "TIME_890t", "dbfId": 120_064, "name": "圣杖埃提耶什", "cost": 10, "type": "WEAPON",
                  "set": "TIME_TRAVEL", "collectible": false },
                { "id": "TIME_890t2", "dbfId": 120_068, "name": "圣地卡拉赞", "cost": 10, "type": "LOCATION",
                  "set": "TIME_TRAVEL", "collectible": false },
                { "id": "TOT_332", "dbfId": 51_108, "name": "姆诺兹多", "cost": 7, "type": "MINION",
                  "set": "TAVERNS_OF_TIME", "collectible": false }
            ]),
        );
        stores.with_cards_mut(|db| {
            let mut pack = hm_data::cards::firestone::empty_firestone_pack();
            pack.version = "1".into();
            pack.related.insert(
                "TOT_332".into(),
                vec!["TIME_890".into(), "TIME_890t".into(), "TIME_890t2".into()],
            );
            pack.related.insert(
                "TIME_890".into(),
                vec!["TIME_890t".into(), "TIME_890t2".into()],
            );
            pack.related.insert(
                "TIME_890t".into(),
                vec!["TIME_890".into(), "TIME_890t2".into()],
            );
            pack.related.insert(
                "TIME_890t2".into(),
                vec!["TIME_890".into(), "TIME_890t".into()],
            );
            db.load_firestone_pack(Some(&pack));
        });

        let parents_for = |scope: Option<RelatedParentScope>| {
            stores.with_cards(|db| {
                let detail = super::card_detail(
                    db,
                    "TIME_890",
                    CardRelatedContext {
                        effect_id: Some("TIME_890".into()),
                        parent_scope: scope,
                        ..Default::default()
                    },
                );
                detail
                    .parents
                    .into_iter()
                    .map(|c| c.card_id)
                    .collect::<Vec<_>>()
            })
        };

        assert!(
            parents_for(Some(RelatedParentScope::Standard)).is_empty(),
            "标准对局不应展示竞技场专属姆诺兹多，也不应把自身衍生物反向归入来源卡牌"
        );
        assert!(
            parents_for(Some(RelatedParentScope::Wild)).is_empty(),
            "狂野对局也不应展示竞技场专属姆诺兹多或自身衍生物"
        );
        assert_eq!(
            parents_for(Some(RelatedParentScope::Arena { game_build: None })),
            ["TOT_332"],
            "竞技场对局仅保留真正的母卡姆诺兹多"
        );
        let child_parents: Vec<String> = stores.with_cards(|db| {
            super::card_detail(
                db,
                "TIME_890t",
                CardRelatedContext {
                    effect_id: Some("TIME_890t".into()),
                    parent_scope: Some(RelatedParentScope::Standard),
                    ..Default::default()
                },
            )
            .parents
            .into_iter()
            .map(|c| c.card_id)
            .collect()
        });
        assert_eq!(
            child_parents,
            ["TIME_890"],
            "查衍生物时应保留可收藏主卡为来源，不把同辈衍生物 TIME_890t2 列为来源"
        );
        let time890_related: Vec<String> = stores.with_cards(|db| {
            super::card_detail(
                db,
                "TIME_890",
                CardRelatedContext {
                    effect_id: Some("TIME_890".into()),
                    parent_scope: Some(RelatedParentScope::Standard),
                    ..Default::default()
                },
            )
            .related
            .into_iter()
            .map(|c| c.card_id)
            .collect()
        });
        assert!(
            time890_related.contains(&"TIME_890t".to_owned())
                && time890_related.contains(&"TIME_890t2".to_owned()),
            "TIME_890 自身衍生物应保留在 related 中：{time890_related:?}"
        );
    }

    /// `card-art:` 回包在阻塞池里算；算的时候 panic 也要回 500，不能把响应器丢下；正常算完原样转交。
    #[test]
    fn card_art_responder_is_answered_even_if_compute_panics() {
        use tauri::http::{Response, StatusCode};
        let answer = |compute: fn() -> Response<Vec<u8>>| {
            let mut got = None;
            tauri::async_runtime::block_on(super::respond_after_blocking(compute, |r| {
                got = Some(r.status());
            }));
            got
        };
        assert_eq!(
            answer(|| panic!("故意 panic")),
            Some(StatusCode::INTERNAL_SERVER_ERROR)
        );
        assert_eq!(
            answer(|| crate::card_art::error_response(StatusCode::NOT_FOUND)),
            Some(StatusCode::NOT_FOUND)
        );
    }

    /// 真实卡库与日志输入经过引擎宿主、规则查询和帧装配，导出浏览器使用的原始回包。
    #[test]
    #[ignore = "explicit host projection export to a dedicated output directory"]
    fn export_highlight_host_projection() {
        use crate::app::{build_frame_with, DataPlane, EngineFrameInput};
        use hm_core::deckstring::DeckDefinition;
        use hm_core::test_support::scenario::deck_code;
        use hm_data::clock::LocalTz;
        use std::{path::PathBuf, sync::Arc};
        // The synthetic Power.log has times of day. Pin the captured session's
        // date and timezone while feeding it through the normal live path.
        const MATCH_START_MS: i64 = 1_794_189_600_000; // 2026-11-09 10:00 UTC+8
        const CAPTURE_NOW_MS: i64 = MATCH_START_MS + 5 * 60_000;
        let out = PathBuf::from(std::env::var_os("HM_D63_EXPORT_DIR").expect("export directory"));
        let input: serde_json::Value =
            serde_json::from_slice(&std::fs::read(out.join("input.json")).expect("frozen input"))
                .unwrap();
        let snapshot: serde_json::Value = serde_json::from_slice(
            &std::fs::read(out.join("cards-snapshot.json")).expect("frozen cards"),
        )
        .unwrap();
        assert_eq!(snapshot["build"], hm_data::cards::db::PAST_SETS_BUILD);
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
        let cache = tempfile::tempdir().unwrap();
        let mut db = hm_data::cards::CardsDb::new(cache.path(), Default::default());
        db.load_from_array_with_build(
            serde_json::from_value(snapshot["cards"].clone()).unwrap(),
            snapshot["build"].as_i64(),
        );
        if input["bundledRelations"] == true {
            let candidates =
                hm_data::data_files::firestone_pack_candidates(cache.path(), &root.join("data"));
            let pack = hm_data::cards::firestone::pick_best_firestone_pack(&candidates);
            db.load_firestone_pack(Some(&pack));
        }
        let db = Arc::new(db);
        let dir = tempfile::tempdir().unwrap();
        let ctx = crate::context::test_context(dir.path());
        ctx.with(|s| s.hs_process_running = true);
        if let Some(settings) = input["settings"].as_object() {
            ctx.write_settings(settings)
                .expect("explicit host settings");
        }
        let mut i18n = crate::context::I18n::default();
        i18n.load(&root.join("locales"), "zh-CN");
        ctx.replace_i18n(i18n);
        ctx.engine().install(crate::engine::Engine::with_local_tz(
            db.clone(),
            "zhCN",
            &root.join("data/rules"),
            LocalTz::Fixed(480),
        ));
        let deck: Option<DeckDefinition> = serde_json::from_value(input["deck"].clone()).unwrap();
        let code = deck.as_ref().map(deck_code);
        ctx.engine()
            .with(|e| {
                e.tracker_mut().set_now(Box::new(|| CAPTURE_NOW_MS));
                if let Some(code) = &code {
                    e.tracker_mut()
                        .set_active_deck(code)
                        .expect("production deck code");
                }
                let loading: Vec<String> =
                    serde_json::from_value(input["loading"].clone()).unwrap();
                e.feed_loading(&loading);
            })
            .expect("installed engine");
        let mut exported = Vec::new();
        for (index, phase) in input["phases"].as_array().unwrap().iter().enumerate() {
            let raw: Vec<String> = serde_json::from_value(phase["power"].clone()).unwrap();
            ctx.engine()
                .with(|e| e.feed_power(&raw, false))
                .expect("installed engine");
            let started = ctx
                .engine()
                .read(|e| e.tracker().game_vm().match_started_at)
                .flatten()
                .expect("parser started match");
            let use_log_match = input["useLogMatch"] == true;
            if !use_log_match {
                assert_eq!(
                    started, MATCH_START_MS,
                    "capture uses the frozen match date"
                );
            }
            let mut replies = Vec::new();
            for query in phase["queries"].as_array().unwrap() {
                let id = query["cardId"].as_str().unwrap();
                let side = query["side"].as_str().unwrap();
                let mut context = json!({"side":side,"matchStartedAt":started + query["staleOffset"].as_i64().unwrap_or(0)});
                if let Some(entity_id) = query["entityId"].as_i64() {
                    context["entityId"] = json!(entity_id);
                }
                let resolved = tauri::async_runtime::block_on(super::resolve_card_context(
                    ctx.engine(),
                    id,
                    Some(&context),
                    query["opponentRow"] == true,
                ));
                let detail = super::card_detail(&db, id, resolved);
                let value = wire(&detail);
                std::fs::write(
                    out.join("last-query.json"),
                    serde_json::to_vec_pretty(&json!({"phase":phase["name"],"query":query,"context":context,"reply":value})).unwrap(),
                ).unwrap();
                let target_matches = |actual: &serde_json::Value, spec: &serde_json::Value| {
                    spec.as_object()
                        .is_some_and(|want| want.iter().all(|(k, v)| actual.get(k) == Some(v)))
                };
                for expected in query["mustContain"].as_array().unwrap() {
                    assert!(
                        value["highlight"]["targets"].as_array().is_some_and(|v| v
                            .iter()
                            .any(|actual| target_matches(actual, expected))),
                        "{}: missing {expected}, actual {}",
                        query["name"],
                        value["highlight"]
                    );
                }
                for forbidden in query["mustNotContain"].as_array().unwrap() {
                    assert!(
                        !value["highlight"]["targets"].as_array().is_some_and(|v| v
                            .iter()
                            .any(|actual| target_matches(actual, forbidden))),
                        "{}: unexpected {forbidden}",
                        query["name"]
                    );
                }
                if query["highlightAbsent"] == true {
                    let empty_or_absent = match value.get("highlight") {
                        None => true,
                        Some(h) => {
                            query["side"] == "opp"
                                && h["scopedOnly"] == true
                                && h["cards"].as_array().is_some_and(Vec::is_empty)
                                && h["targets"].as_array().is_some_and(Vec::is_empty)
                        }
                    };
                    assert!(empty_or_absent, "{}: {value}", query["name"]);
                }
                replies.push(json!({"name":query["name"],"request":{"cardId":id,"context":context},"reply":value}));
            }
            let frame_input = EngineFrameInput::collect(ctx.engine());
            let settings = ctx.frame_settings(true);
            let frame = ctx
                .with(|shell| {
                    build_frame_with(
                        shell,
                        settings,
                        frame_input,
                        index as i64 + 1,
                        &DataPlane::default(),
                    )
                })
                .to_state_map();
            exported.push(json!({"phase":phase["name"],"frame":frame,"queries":replies}));
        }
        std::fs::write(out.join("host-projection.json"), serde_json::to_vec_pretty(&json!({"input":input,"deckCode":code,"cardsBuild":snapshot["build"],"phases":exported})).unwrap()).unwrap();
    }
}
