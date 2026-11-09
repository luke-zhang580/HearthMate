//! 战绩 / 竞技场 / 备份导出。
//!
//! 存储层是 [`crate::stores::Stores`]。命令体一律在 `Ctx` 锁**之外**
//! 调存储（`Ctx` 锁内禁止 IO，见 [`crate::context`] 的锁约定）。
//!
//! # 返回形状：不是所有命令都有 `{ok,error}` 信封
//!
//! 下面几条**返回裸数据**，加信封会让既有 UI 分支全走错（越权时才是
//! `forbidden` 信封，经 `IpcReply::Failed` 写出）：
//!
//! | 通道 | 返回 |
//! | --- | --- |
//! | `get-match-page` | `MatchPageReply`（薄行、版本游标、增量删除键与重置标记） |
//! | `get-match-detail` | `MatchDetailReply`（按稳定键取单局展开明细） |
//! | `get-match-summary` | `MatchSummary` 本体 |
//! | `get-archive-summary` | `ArchiveSummaryReply`（`{ total, months, nonBgTotal, bgTotal, firstMonth?, lastMonth? }`） |
//! | `get-arena-runs` | 轮次数组（倒序，元素 `ArenaRunRow`） |
//! | `set-match-note` | 裸 `bool` |
//! | `set-arena-mode` | 裸三态串 `"ok" \| "unchanged" \| "notFound"`（`ArenaModeSetResult`） |
//!
//! 其余：`import-opp-from-match` 回 `IpcResult`；三条存盘（CSV / 回放 / 分享图）回 `IpcSavedPath`；
//! `backup-data` / `clear-matches` 回 `IpcReply<BackupDataReply>` / `IpcReply<ClearMatchesReply>`；
//! `restore-data` / `export-diagnostics` 回 `RestoreDataReply` / `DiagnosticsExportReply`。全部是契约类型
//! （`hm_contract::ipc`），线上字节与原手拼相同（本模块用例对拍）。
//!
//! 带文件对话框的几条统一走 `crate::ipc::dialog`，取消一律 `{ ok: false, error: "cancel" }`。

// Tauri 的**异步**命令一旦带上 `State<'_, _>` 这样的生命周期参数，返回类型就必须是
// `Result<_, E>`（否则 `#[tauri::command]` 展开时借用活不过 future）。我们这几条命令
// 从不返回 `Err`——失败一律走回包里的 `{ok:false,error}` 形状，与同步命令一致。
// 因此这里的 `Result<_, ()>` 是纯粹的类型学噪声，显式豁免。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_contract::ipc::{
    ArchiveSummaryReply, ArenaModeSetResult, ArenaRunRow, BackupDataReply, BackupPackageInfo,
    BackupUsage, BackupUsageReply, ClearMatchesReply, DeleteBackupsReply, DiagnosticsExportReply,
    IpcErrorCode, IpcReply, IpcResult, IpcSavedPath, MatchDetailReply, MatchPageReply,
    RestoreDataAction, RestoreDataReply,
};
use hm_contract::types::MatchSummary;
use hm_domain::ipc_validate as validate;
use serde_json::{json, Value};
use tauri::{AppHandle, Manager as _, State, Window};

use hm_data::matches::filter::MatchFilter;

use crate::context::{AppContext, RestoreState};

#[cfg(windows)]
mod share_clipboard;
use crate::ipc::dialog::{pick_folder, pick_folder_from, pick_save_file};
use crate::stores::backup_quota::{backup_quota_cap_bytes, enforce_backup_quota_logged};

/// [`validate::MatchFilterQuery`] → [`MatchFilter`]（`None` = 不筛）。`get-archetype-matrix` 共用。
pub(crate) fn filter_of(query: &validate::MatchFilterQuery) -> MatchFilter {
    let validate::MatchFilterQuery {
        game_type,
        my_class,
        result,
        opp_name,
        format_type,
        month,
        opp_class,
        note,
        coin_play,
        duration,
        rank_tier,
    } = query.clone();
    MatchFilter {
        game_type,
        my_class,
        result,
        opp_name,
        format_type,
        month,
        opp_class,
        note,
        coin_play,
        duration,
        rank_tier,
    }
}

/// 主播模式的对手名替换文案。
///
/// 键是 `mask.opponent`——`streamer.opponent` 在 `locales/` 里根本不存在，取它只会一路
/// 回落到硬编码的「对手」，英文界面的战绩列表于是显示中文。
fn mask_label(ctx: &AppContext) -> Option<String> {
    ctx.read_settings(|c| {
        c.settings
            .flag("streamerMode")
            .then(|| c.i18n.t("mask.opponent", "对手").to_string())
    })
}

/* ───────────────────────────── 战绩 ───────────────────────────── */

/// 通道 `get-match-page`：分页 + 游标。
///
/// `recordKey` 取自**未脱敏**的原始记录（下标对齐）——主播模式只改 `oppName`，
/// 键必须还是能定位到那条记录的那个，否则「写备注」会落空。
#[tauri::command]
pub async fn get_match_page(
    app: AppHandle,
    window: Window,
    query: Option<Value>,
) -> Result<IpcReply<MatchPageReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        get_match_page_blocking(window, app.state::<AppContext>(), query)
    })
    .await
}

fn get_match_page_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    query: Option<Value>,
) -> IpcReply<MatchPageReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-match-page") {
        return IpcReply::Failed(denied);
    }
    let q = validate::parse_match_page_query(query.as_ref());
    let include_archived = validate::parse_include_archived(query.as_ref());
    IpcReply::Data(match_page_payload(
        &ctx.stores(),
        &q,
        include_archived,
        mask_label(&ctx).as_deref(),
    ))
}

/// `get-match-page` 的业务体（与命令分开，便于用真存储做行为测试）。
pub(crate) fn match_page_payload(
    stores: &crate::stores::Stores,
    q: &validate::MatchPageQuery,
    include_archived: bool,
    mask: Option<&str>,
) -> MatchPageReply {
    let filter = filter_of(&q.filter);
    let mut page = stores
        .matches()
        .page(hm_data::matches::store::MatchListQuery {
            sort: q.sort,
            offset: q.offset,
            limit: q.limit,
            filter: Some(&filter),
            include_archived,
            before: q.before.as_deref(),
            base_revision: q.base_revision,
            since_revision: q.since_revision,
            oldest_key: q.oldest_key.as_deref(),
        });
    if let Some(label) = mask {
        for row in &mut page.records {
            if row.opp_name.is_some() {
                row.opp_name = Some(label.to_owned());
            }
        }
    }
    page
}

/// 展开一局时才读取明细；稳定键可定位活动集或归档，失败明确回 notFound。
#[tauri::command]
pub async fn get_match_detail(
    app: AppHandle,
    window: Window,
    key: Option<Value>,
) -> Result<IpcReply<MatchDetailReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-match-detail") {
            return IpcReply::Failed(denied);
        }
        let key = validate::parse_match_key(key.as_ref());
        let ctx = app.state::<AppContext>();
        match_detail_payload(&ctx.stores(), &key).map_or_else(
            || IpcReply::Failed(IpcResult::failure(IpcErrorCode::NotFound)),
            IpcReply::Data,
        )
    })
    .await
}

pub(crate) fn match_detail_payload(
    stores: &crate::stores::Stores,
    key: &str,
) -> Option<MatchDetailReply> {
    stores.matches().detail(key)
}

/// 通道 `get-match-summary`（**裸 `MatchSummary`**，无信封）。
#[tauri::command]
pub async fn get_match_summary(
    app: AppHandle,
    window: Window,
    query: Option<Value>,
) -> Result<IpcReply<MatchSummary>, ()> {
    crate::ipc::blocking(app, move |app| {
        get_match_summary_blocking(window, app.state::<AppContext>(), query)
    })
    .await
}

fn get_match_summary_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    query: Option<Value>,
) -> IpcReply<MatchSummary> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-match-summary") {
        return IpcReply::Failed(denied);
    }
    IpcReply::Data(match_summary_payload(&ctx.stores(), query.as_ref()))
}

/// `get-match-summary` 的业务体（与命令分开，便于用真存储做行为测试）。
///
/// 摘要本体 + 宿主派生的展示投影（分享图数字、段位折线 / MMR 曲线 / 月度趋势 / 筛选选项 /
/// 战棋四格，见 `MatchStore::summary_reply`）。存储层的摘要本体与金标不带这些字段，只在回包上附。
pub(crate) fn match_summary_payload(
    stores: &crate::stores::Stores,
    query: Option<&Value>,
) -> MatchSummary {
    let f = filter_of(&validate::parse_match_filter(query));
    let include_archived = validate::parse_include_archived(query);
    stores.matches().summary(&f, include_archived)
}

/// 通道 `get-archive-summary`（**裸 [`hm_contract::ipc::ArchiveSummaryReply`]**，无信封）：战绩页「归档概览」
/// 的数据源。
#[tauri::command]
pub async fn get_archive_summary(
    app: AppHandle,
    window: Window,
) -> Result<IpcReply<ArchiveSummaryReply>, ()> {
    crate::ipc::blocking(app, move |app| {
        get_archive_summary_blocking(window, app.state::<AppContext>())
    })
    .await
}

fn get_archive_summary_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
) -> IpcReply<ArchiveSummaryReply> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-archive-summary") {
        return IpcReply::Failed(denied);
    }
    IpcReply::Data(archive_summary_payload(&ctx.stores()))
}

/// `get-archive-summary` 的业务体。
///
/// 只读归档按月聚合索引（一次 `archive_index()`，命中内存 / 盘上索引就不重读归档）：`total` 含战棋、
/// `months` 只算非战棋，其余字段由这两项派生，形状由契约类型定义。
/// 不接筛选、不看「含归档」开关：概览描述的是归档本身。
pub(crate) fn archive_summary_payload(stores: &crate::stores::Stores) -> ArchiveSummaryReply {
    stores.matches().archive_summary()
}

/// 通道 `set-match-note`（**裸 `bool`**）。
#[tauri::command]
pub async fn set_match_note(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<bool>, ()> {
    crate::ipc::blocking(app, move |app| {
        set_match_note_blocking(window, app.state::<AppContext>(), payload)
    })
    .await
}

fn set_match_note_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<bool> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "set-match-note") {
        return IpcReply::Failed(denied);
    }
    let Some(p) = validate::parse_match_note_payload(payload.as_ref()) else {
        return IpcReply::Data(false);
    };
    let ok = ctx
        .stores()
        .matches()
        .set_note(&p.key, &p.note)
        .unwrap_or_else(|e| {
            tracing::warn!("[matches] 写备注失败：{e}");
            false
        });
    IpcReply::Data(ok)
}

/// 按战绩键取一条整记录：活动集优先，查不到再查归档。
///
/// 「含归档」范围里展开的归档行也有「导入对手卡组」「导出回放」——两者只读这一条；旧实现只在
/// 活动集（`m.list()`）里找，归档行必然回 notFound。
pub(crate) fn find_match_record(
    stores: &crate::stores::Stores,
    key: &str,
) -> Option<hm_contract::types::MatchRecord> {
    stores.matches().find_record(key)
}

/// 通道 `import-opp-from-match`：把某条战绩里的对手卡组载入追踪器。
#[tauri::command]
pub async fn import_opp_from_match(
    app: AppHandle,
    window: Window,
    key: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        import_opp_from_match_blocking(app.clone(), window, app.state::<AppContext>(), key)
    })
    .await
}

fn import_opp_from_match_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    key: Option<Value>,
) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "import-opp-from-match") {
        return denied;
    }
    let key = validate::parse_match_key(key.as_ref());
    let code = match opp_deck_code_from_match(&ctx.stores(), &key) {
        Ok(code) => code,
        Err(failed) => return failed,
    };
    let err = ctx.engine().import_opponent_deck(&code);
    if err.is_none() {
        crate::bus::broadcast(&app);
    }
    crate::ipc::deck::import_reply(err)
}

/// `import-opp-from-match` 的前半（无引擎，便于用真存储测）：按战绩键取记录、由对手职业与打出过的牌拼一份
/// 对应对局格式的卡组码。失败时是回给渲染层的信封：键为空 / 记录不在 / 没有打出记录 `notFound`，职业反查不到英雄或
/// 编码失败 `badCode`，打出的牌一张都查不到 `noDeck`。
pub(crate) fn opp_deck_code_from_match(
    stores: &crate::stores::Stores,
    key: &str,
) -> Result<String, IpcResult> {
    if key.is_empty() {
        return Err(IpcResult::failure(IpcErrorCode::NotFound));
    }
    let Some(record) = find_match_record(stores, key) else {
        return Err(IpcResult::failure(IpcErrorCode::NotFound));
    };
    let played = record.opp_played.clone().unwrap_or_default();
    if played.is_empty() {
        return Err(IpcResult::failure(IpcErrorCode::NotFound));
    }
    let hero = stores.with_cards(|db| {
        hm_core::deckstring::hero_dbf_for_class(record.opp_class.as_deref(), |id| {
            db.get(id).map(|c| c.dbf_id)
        })
    });
    let Some(hero) = hero else {
        return Err(IpcResult::failure(IpcErrorCode::BadCode));
    };
    let cards = stores.with_cards(|db| {
        hm_core::deckstring::played_to_deck_cards(
            played.iter().map(|p| (p.card_id.as_str(), p.count)),
            |id| db.get(id).map(|c| c.dbf_id),
        )
    });
    if cards.is_empty() {
        return Err(IpcResult::failure(IpcErrorCode::NoDeck));
    }
    let deck = hm_core::deckstring::DeckDefinition {
        format: match record.format_type.as_deref() {
            Some("FT_WILD") => 1,
            Some("FT_CLASSIC") => 3,
            Some("FT_TWIST") => 4,
            _ => 2,
        },
        heroes: vec![hero],
        cards,
        sideboards: Vec::new(),
    };
    hm_core::deckstring::encode_deckstring(&deck)
        .map_err(|_| IpcResult::failure(IpcErrorCode::BadCode))
}

/* ───────────────────────────── 竞技场 ───────────────────────────── */

/// 通道 `get-arena-runs`（**裸数组**，倒序；元素是契约 [`ArenaRunRow`]）。
///
/// 进行中的那一轮额外挂 `offer`（内存三选一候选 + `arena_pick_score` 评分）——
/// 它随进程内内存观测与引擎发布的快照变化，不进记忆化的轮次行，在这里按需附加。
#[tauri::command]
pub async fn get_arena_runs(
    app: AppHandle,
    window: Window,
) -> Result<IpcReply<Vec<ArenaRunRow>>, ()> {
    crate::ipc::blocking(app, move |app| {
        get_arena_runs_blocking(window, app.state::<AppContext>())
    })
    .await
}

fn get_arena_runs_blocking(
    window: Window,
    ctx: State<'_, AppContext>,
) -> IpcReply<Vec<ArenaRunRow>> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-arena-runs") {
        return IpcReply::Failed(denied);
    }
    let cloud_enabled = ctx.read_settings(|c| c.settings.flag("cloudStatsEnabled"));
    let stores = ctx.stores();
    let mut rows = stores.arena_runs_payload(cloud_enabled);
    let current_id = stores.arena().current().map(|r| r.id);
    let Some(current_id) = current_id else {
        return IpcReply::Data(rows);
    };
    // 只算一次：命中的行最多一条（进行中的那轮）
    let mut offer: Option<Option<hm_contract::types::ArenaOfferVM>> = None;
    for row in rows
        .iter_mut()
        .filter(|row| !row.done.unwrap_or(false) && row.id == current_id)
    {
        let built = offer
            .get_or_insert_with(|| {
                stores.build_arena_offer(
                    &crate::app::arena_offer_input(&ctx.engine().snapshot().hs),
                    cloud_enabled,
                )
            })
            .clone();
        if built.is_some() {
            row.offer = built;
        }
    }
    IpcReply::Data(rows)
}

/// 通道 `set-arena-mode`（**裸三态串**）：手工纠正某轮的普通 / 地下模式。
#[tauri::command]
pub async fn set_arena_mode(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcReply<ArenaModeSetResult>, ()> {
    crate::ipc::blocking(app, move |app| {
        set_arena_mode_blocking(app.clone(), window, app.state::<AppContext>(), payload)
    })
    .await
}

fn set_arena_mode_blocking(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    payload: Option<Value>,
) -> IpcReply<ArenaModeSetResult> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "set-arena-mode") {
        return IpcReply::Failed(denied);
    }
    let Some(p) = validate::parse_arena_mode_payload(payload.as_ref()) else {
        return IpcReply::Data(ArenaModeSetResult::NotFound);
    };
    let stores = ctx.stores();
    let result = stores
        .arena()
        .set_run_mode(&p.run_id, p.mode, stores.match_snapshot().revision);
    // 只有真的改了才抬版本号并广播（`unchanged` 不抬）
    if result == hm_data::arena::store::SetRunModeResult::Ok {
        crate::bus::broadcast(&app);
    }
    IpcReply::Data(arena_mode_reply(result))
}

/// 存储层的改模式结论 → 线上三态串（`ok` / `unchanged` / `notFound`）。
fn arena_mode_reply(result: hm_data::arena::store::SetRunModeResult) -> ArenaModeSetResult {
    match result {
        hm_data::arena::store::SetRunModeResult::Ok => ArenaModeSetResult::Ok,
        hm_data::arena::store::SetRunModeResult::Unchanged => ArenaModeSetResult::Unchanged,
        hm_data::arena::store::SetRunModeResult::NotFound => ArenaModeSetResult::NotFound,
    }
}

/// 通道 `export-matches-csv`：主播模式默认脱敏，只有显式勾选才保留真实名称。
#[tauri::command]
pub async fn export_matches_csv(
    app: AppHandle,
    window: Window,
    opts: Option<Value>,
) -> Result<IpcSavedPath, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "export-matches-csv") {
        return Ok(denied.into());
    }
    let parsed = validate::parse_csv_export_opts(opts.as_ref());
    let include_archived = parsed.include_archived;
    let preserve_real_names = parsed.preserve_real_names;
    // filter 省略 = 全量导出（老行为）
    let filter = parsed.filter.as_ref().map(filter_of);
    let Some(path) =
        pick_save_file(&app, validate::MATCHES_CSV_DEFAULT_NAME, "CSV", &["csv"]).await
    else {
        return Ok(IpcSavedPath::failure(IpcErrorCode::Cancel));
    };
    // 读战绩 + 生成 CSV + 写盘在阻塞线程池里
    crate::ipc::blocking(app, move |app| {
        let ctx = app.state::<AppContext>();
        write_matches_csv(
            &ctx,
            &path,
            filter.as_ref(),
            include_archived,
            preserve_real_names,
        )
    })
    .await
}

/// 导出 CSV 的正文：matches 锁内只取活动集快照与归档字节范围，归档读取（1 万条约
/// 60 MB）/ 反序列化 / 去重 / 筛选 / 脱敏 / 生成 CSV 全在锁外——旧实现整段持锁，勾「含归档」导出时
/// 正好一局结束，落库、局末查表、分页 / 汇总都要等它做完。读归档的结果再短暂回到锁内记 / 清 issue。
pub(crate) fn matches_csv_text(
    stores: &crate::stores::Stores,
    filter: Option<&MatchFilter>,
    include_archived: bool,
    mask: Option<&str>,
) -> String {
    let snapshot = stores.matches().export_snapshot(include_archived);
    let (all, archive_error) = snapshot.into_csv_records();
    if include_archived {
        stores
            .matches()
            .note_export_archive_read(archive_error.as_ref());
    }
    let mut rows: Vec<hm_contract::types::MatchRecord> = all
        .into_iter()
        .filter(|r| hm_data::matches::filter::matches_filter(r, filter, Default::default()))
        .collect();
    if let Some(label) = mask {
        hm_domain::streamer::mask_match_opponent_names(&mut rows, label);
    }
    hm_data::matches::csv::matches_to_csv(&rows, Default::default())
}

/// `export-matches-csv` 选完路径之后的落盘段。
fn write_matches_csv(
    ctx: &AppContext,
    path: &std::path::Path,
    filter: Option<&MatchFilter>,
    include_archived: bool,
    preserve_real_names: bool,
) -> IpcSavedPath {
    // 先取得设置中的脱敏文案，再调用战绩服务导出；设置内容锁不跨存储调用。
    let export_mask = (!preserve_real_names).then(|| mask_label(ctx)).flatten();
    let stores = ctx.stores();
    let csv = matches_csv_text(&stores, filter, include_archived, export_mask.as_deref());
    match hm_data::fs::write_file_atomic(
        path,
        csv.as_bytes(),
        hm_data::fs::AtomicWriteOptions::fast(),
    ) {
        Ok(()) => IpcSavedPath::saved(&path.to_string_lossy()),
        Err(e) => {
            tracing::warn!("[export] csv 写盘失败：{e}");
            IpcSavedPath::failure(IpcErrorCode::Write)
        }
    }
}

/// 通道 `export-match-replay`：导出单局回放件。
#[tauri::command]
pub async fn export_match_replay(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<IpcSavedPath, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "export-match-replay") {
        return Ok(denied.into());
    }
    let parsed = validate::parse_replay_export_opts(payload.as_ref());
    let key = parsed.key;
    let preserve_real_names = parsed.preserve_real_names;
    if key.is_empty() {
        return Ok(IpcSavedPath::failure(IpcErrorCode::NotFound));
    }
    // 在阻塞线程池中读取脱敏文案并通过战绩服务查询记录。
    let lookup_key = key.clone();
    let found = crate::supervise::blocking_logged("[export] 查找待导出的对局", {
        let app = app.clone();
        move || {
            let ctx = app.state::<AppContext>();
            // 与 CSV 相同，先取得设置中的脱敏文案；释放设置内容锁后再查询战绩。
            let export_mask = (!preserve_real_names).then(|| mask_label(&ctx)).flatten();
            find_match_record(&ctx.stores(), &lookup_key).map(|record| (record, export_mask))
        }
    })
    .await
    .flatten();
    let Some((mut record, export_mask)) = found else {
        return Ok(IpcSavedPath::failure(IpcErrorCode::NotFound));
    };
    if let Some(label) = export_mask.as_deref() {
        hm_domain::streamer::mask_match_opponent_names(std::slice::from_mut(&mut record), label);
    }
    let safe: String = key
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
        .take(24)
        .collect();
    let name = format!(
        "hearthmate-replay-{}.json",
        if safe.is_empty() { "match" } else { &safe }
    );
    let Some(path) = pick_save_file(&app, &name, "JSON", &["json"]).await else {
        return Ok(IpcSavedPath::failure(IpcErrorCode::Cancel));
    };
    let body = json!({
        "version": 1,
        "exportedAt": hm_data::clock::system_now_ms(),
        "record": record,
    });
    let text = serde_json::to_string_pretty(&body).expect("serde_json::Value 序列化不会失败");
    crate::ipc::blocking(app, move |_app| {
        match hm_data::fs::write_file_atomic(
            &path,
            text.as_bytes(),
            hm_data::fs::AtomicWriteOptions::fast(),
        ) {
            Ok(()) => IpcSavedPath::saved(&path.to_string_lossy()),
            Err(e) => {
                tracing::warn!("[export] replay 写盘失败：{e}");
                IpcSavedPath::failure(IpcErrorCode::Write)
            }
        }
    })
    .await
}

/// PNG 的 `IHDR` 宽高（前 8 字节是签名，之后 4 字节长度 + `IHDR` + 8 字节宽高）。
///
/// 不引图像解码库：分享图是渲染层用 `canvas.toDataURL('image/png')` 生成的，
/// 只需要尺寸闸门（`share_image_size_ok`），不需要真解码像素。
fn png_size(bytes: &[u8]) -> Option<(f64, f64)> {
    const SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    if bytes.len() < 33 || bytes[..8] != SIGNATURE || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((f64::from(w), f64::from(h)))
}

/// 通道 `save-share-image`：把渲染层画好的分享图落盘，写成之后再复制进剪贴板。
///
/// 复制：PNG 经 tauri `image-png` 特性解码，Windows
/// 使用显式剪贴板窗口所有者。复制失败不算失败（图已经在盘上），只记 warn，回包仍是成功形状，
/// 另带 `error: "clipboard"`（见 `share_saved_reply`）供渲染层区分；落盘与错误码口径不变。
#[tauri::command]
pub async fn save_share_image(
    app: AppHandle,
    window: Window,
    data_url: Option<Value>,
) -> Result<IpcSavedPath, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "save-share-image") {
        return Ok(denied.into());
    }
    let Some(data_url) = validate::parse_share_image_data_url(data_url.as_ref()) else {
        return Ok(IpcSavedPath::failure(IpcErrorCode::BadData));
    };
    let Some(png) = decode_share_png(&data_url) else {
        return Ok(IpcSavedPath::failure(IpcErrorCode::BadData));
    };
    let name =
        validate::share_png_default_name(&hm_data::clock::iso_utc(hm_data::clock::system_now_ms()));
    let Some(path) = pick_save_file(&app, &name, "PNG", &["png"]).await else {
        return Ok(IpcSavedPath::failure(IpcErrorCode::Cancel));
    };
    crate::ipc::blocking(app, move |app| {
        match hm_data::fs::write_file_atomic(&path, &png, hm_data::fs::AtomicWriteOptions::fast()) {
            // 先落盘后复制：落盘失败就不碰剪贴板
            Ok(()) => share_saved_reply(&path, copy_share_image(&app, &png)),
            Err(e) => {
                tracing::warn!("[share] 保存失败：{e}");
                // 这一条的兜底码是 'error' 而不是 'write'
                IpcSavedPath::failure(IpcErrorCode::Error)
            }
        }
    })
    .await
}

/// 分享图已落盘、但没能复制进剪贴板时，成功回包上附带的标记（不是失败码，`ok` 仍为 `true`）。
const SHARE_CLIPBOARD_FAILED: &str = "clipboard";

/// 分享图落盘成功的回包：`{ ok: true, path }`；没复制进剪贴板时另带 `error: "clipboard"`。
///
/// 两个渲染层都先认 `ok && path`，这个附注不改变现有分支；文案 `matches.share.ok` 只说「已保存」，
/// 复制成功时的 `matches.share.okCopied` 由渲染层按「没有这个附注」挑。
fn share_saved_reply(path: &std::path::Path, copied: bool) -> IpcSavedPath {
    let mut reply = IpcSavedPath::saved(&path.to_string_lossy());
    if !copied {
        reply.error = Some(SHARE_CLIPBOARD_FAILED.to_string());
    }
    reply
}

/// 把分享图写进系统剪贴板：写成回 `true`；解码或写入失败只记 warn。
fn copy_share_image(app: &AppHandle, png: &[u8]) -> bool {
    let copied = tauri::image::Image::from_bytes(png)
        .map_err(|e| e.to_string())
        .and_then(|img| write_share_clipboard(app, png, &img).map_err(|e| e.to_string()));
    match copied {
        Ok(()) => true,
        Err(e) => {
            tracing::warn!("[share] 分享图已保存，复制到剪贴板失败：{e}");
            false
        }
    }
}

#[cfg(windows)]
fn write_share_clipboard(
    _app: &AppHandle,
    png: &[u8],
    img: &tauri::image::Image<'_>,
) -> Result<(), share_clipboard::Error> {
    share_clipboard::write(png, img.rgba(), img.width(), img.height())
}

#[cfg(not(windows))]
fn write_share_clipboard(
    app: &AppHandle,
    _png: &[u8],
    img: &tauri::image::Image<'_>,
) -> tauri_plugin_clipboard_manager::Result<()> {
    use tauri_plugin_clipboard_manager::ClipboardExt as _;
    app.clipboard().write_image(img)
}

/// 已通过 URL 守卫的分享图：解码并检查 PNG 尺寸，成功后才打开保存窗口。
fn decode_share_png(data_url: &str) -> Option<Vec<u8>> {
    // URL 校验器保留完整 data URL；解码器只接收逗号之后的 Base64 正文。
    let png = decode_base64(data_url.strip_prefix(validate::SHARE_PNG_PREFIX)?)?;
    let (w, h) = png_size(&png)?;
    validate::share_image_size_ok(w, h).then_some(png)
}

/// 标准 base64 解码（分享图 dataURL 的正文；非法字符一律判失败）。
fn decode_base64(text: &str) -> Option<Vec<u8>> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut lookup = [255u8; 256];
    for (i, b) in TABLE.iter().enumerate() {
        lookup[*b as usize] = u8::try_from(i).ok()?;
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut bits = 0u32;
    for b in text.bytes() {
        if b == b'=' {
            break;
        }
        if b.is_ascii_whitespace() {
            continue;
        }
        let v = lookup[b as usize];
        if v == 255 {
            return None;
        }
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(u8::try_from((acc >> bits) & 0xff).ok()?);
        }
    }
    Some(out)
}

/// 通道 `backup-data`：把 userData 打进固定的 `userData/backups`。
///
/// 顺序是硬要求：先冲刷（设置合并写 / 竞技场防抖 / 品质 / 重试队列），再复制；
/// 复制走暂存目录 `.hearthmate-backup-<pid>-<ms>.tmp`，全部就绪后 `rename` 原子发布。
///
/// `includeReplays`（设置页「备份包含回放片段」复选框）：缺省带回放片段整树，严格 `false` 才不带
/// （[`validate::parse_backup_include_replays`]）。
#[tauri::command]
pub async fn backup_data(
    app: AppHandle,
    window: Window,
    include_replays: Option<Value>,
) -> Result<IpcReply<BackupDataReply>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "backup-data") {
        return Ok(IpcReply::Failed(denied));
    }
    let include_replays = validate::parse_backup_include_replays(include_replays.as_ref());
    // 冲刷（设置 / 存储写盘）与复制都在阻塞线程池里
    let out = crate::ipc::blocking(app, move |app| {
        let ctx = app.state::<AppContext>();
        backup_context_reply(&ctx, include_replays)
    })
    .await
    .unwrap_or_else(|()| BackupDataReply::failed(IpcErrorCode::Write));
    Ok(IpcReply::Data(out))
}

fn backup_context_reply(ctx: &AppContext, include_replays: bool) -> BackupDataReply {
    let stores = ctx.stores();
    if let Err(error) = ctx.flush_settings() {
        tracing::warn!("[backup] 设置冲刷失败，放弃备份：{error}");
        return BackupDataReply::failed(IpcErrorCode::Write);
    }
    stores.cancel_arena_contains();
    let user_data = ctx.paths().user_data.clone();
    let parent = hm_data::fs::backup::backups_dir(&user_data);
    let reply = backup_stores_reply(&stores, &parent, ctx.app_version(), include_replays);
    // 手动备份发布后清理较旧的自动备份，结论随回包给渲染层。
    apply_backup_quota(reply, &user_data, backup_quota_cap(ctx))
}

/// `backup-data` 设置冲刷之后的业务体（便于用真存储测）：先冲刷存储（失败即 `write`），
/// 再在各自的锁内复制。成功 `{ ok: true, copied, path }`（整树里有没跟随的链接时追加 `skippedLinks`），
/// 失败 `{ ok: false, copied: [], error: "write" }`。
/// `include_replays = false` 不带回放片段整树。
pub(crate) fn backup_stores_reply(
    stores: &crate::stores::Stores,
    parent: &std::path::Path,
    version: &str,
    include_replays: bool,
) -> BackupDataReply {
    if let Err(e) = stores.flush_for_backup() {
        tracing::warn!("[backup] 冲刷失败，放弃备份：{e}");
        return BackupDataReply::failed(IpcErrorCode::Write);
    }
    if let Err(e) = std::fs::create_dir_all(parent) {
        tracing::warn!("[backup] 创建备份目录失败，放弃备份：{e}");
        return BackupDataReply::failed(IpcErrorCode::Write);
    }
    let user_data = stores.paths().user_data.clone();
    run_backup_with(parent, &user_data, version, include_replays, |staging| {
        stores.backup_copy_into(staging, &mut |_| {})
    })
}

/// [`backup_stores_reply`] 的线上形状（`Value`）：给只看 JSON 的用例（含 `stores` 模块的备份用例）用。
#[cfg(test)]
pub(crate) fn backup_stores_into(
    stores: &crate::stores::Stores,
    parent: &std::path::Path,
    version: &str,
) -> Value {
    serde_json::to_value(backup_stores_reply(stores, parent, version, true)).expect("序列化")
}

#[cfg(test)]
fn run_backup(parent: &std::path::Path, user_data: &std::path::Path, version: &str) -> Value {
    run_backup_replays(parent, user_data, version, true)
}

/// [`run_backup`] 可选不带回放片段（`includeReplays: false`）。
#[cfg(test)]
fn run_backup_replays(
    parent: &std::path::Path,
    user_data: &std::path::Path,
    version: &str,
    include_replays: bool,
) -> Value {
    use hm_data::fs::backup as bk;
    let out = run_backup_with(parent, user_data, version, include_replays, |staging| {
        bk::backup_copy_user_data_files(&bk::BACKUP_USER_DATA_FILES, user_data, staging)
    });
    serde_json::to_value(out).expect("序列化")
}

/// 暂存目录 → 复制（`copy_files` 负责白名单文件）→ 目录树 → manifest → 原子改名发布；树里跳过的链接随回包
/// 交给渲染层。
fn run_backup_with(
    parent: &std::path::Path,
    user_data: &std::path::Path,
    version: &str,
    include_replays: bool,
    copy_files: impl FnOnce(&std::path::Path) -> Result<Vec<String>, hm_data::fs::FsError>,
) -> BackupDataReply {
    let now = hm_data::clock::system_now_ms();
    let iso = hm_data::clock::iso_utc(now);
    // 缺省含回放片段；设置页「备份包含回放片段」取消勾选时 `includeReplays: false` 只带皮肤树
    let trees = hm_data::fs::backup::backup_trees(include_replays);
    match hm_data::fs::backup::publish_backup_with_links(
        parent, user_data, version, &iso, now, "", trees, copy_files,
    ) {
        Ok(published) => BackupDataReply::published(
            published.dir.to_string_lossy().into_owned(),
            published.copied,
        )
        .with_skipped_links(published.skipped_links),
        Err(e) => {
            tracing::warn!("[backup] 失败：{e}");
            BackupDataReply::failed(IpcErrorCode::Write)
        }
    }
}

/* ─────────────── 备份占用上限（用户 2026-10-11 裁定） ───────────────
 * 默认 2 GB、用户可改（`backupQuotaGb`，0 = 不限）；手动备份从不自动删；超限先自动清理较旧的自动备份
 * （每类保留最新一份），仍超限由主窗弹窗请用户勾选删除（`get-backup-usage` / `delete-backups`）。
 * 清点与清理在 hm-data（`fs::backup_quota`）；GB → 字节换算与「清理 + 记日志」在 `crate::stores::backup_quota`
 *（启动换入恢复也要调，放这里会让 app → ipc 成环），这里只取设置、挂点与回包。 */

/// 当前设置的备份占用上限（字节，0 = 不限）。
pub(crate) fn backup_quota_cap(ctx: &AppContext) -> u64 {
    backup_quota_cap_bytes(ctx.read_settings(|c| c.settings.typed().backup_quota_gb))
}

/// `backup-data` 成功后挂自动清理，把结论写进回包的 `overCap` / `pruned`；失败的回包原样返回（不清理）。
pub(crate) fn apply_backup_quota(
    reply: BackupDataReply,
    user_data: &std::path::Path,
    cap_bytes: u64,
) -> BackupDataReply {
    if !reply.ok {
        return reply;
    }
    let report = enforce_backup_quota_logged(user_data, cap_bytes, "backup");
    let pruned = u32::try_from(report.pruned.len()).unwrap_or(u32::MAX);
    reply.with_quota(report.over_cap, pruned)
}

/// 单元枚举的 serde 名（改名后的字符串）：这类枚举只会序列化成 JSON 字符串，失败不了；给空串或 `None`
/// 会把真实的种类 / 原因静默抹掉。
fn serde_name<T: serde::Serialize>(value: T) -> String {
    match serde_json::to_value(value).expect("单元枚举序列化不会失败") {
        Value::String(name) => name,
        other => unreachable!("单元枚举序列化成 JSON 字符串，不会是 {other}"),
    }
}

/// 统计 → 契约 [`BackupUsage`]（清单新的在前；`kind` 取 hm-data `BackupKind` 自己的 serde 名）。
pub(crate) fn backup_usage_of(user_data: &std::path::Path, cap_bytes: u64) -> BackupUsage {
    use hm_data::fs::backup_quota as bq;
    let report = bq::backup_usage(user_data, cap_bytes);
    let mut packages: Vec<BackupPackageInfo> = bq::list_backup_packages(user_data)
        .into_iter()
        .map(|p| BackupPackageInfo {
            kind: serde_name(p.kind),
            bytes: p.bytes,
            created_at: p.created_at,
            name: p.name,
        })
        .collect();
    packages.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.name.cmp(&a.name))
    });
    BackupUsage {
        total_bytes: report.total_bytes,
        cap_bytes: report.cap_bytes,
        over_cap: report.over_cap,
        packages,
    }
}

/// 通道 `get-backup-usage`（只限主窗，无入参）：备份占用与包清单（渲染层超限弹窗用）。
#[tauri::command]
pub async fn get_backup_usage(
    app: AppHandle,
    window: Window,
) -> Result<IpcReply<BackupUsageReply>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-backup-usage") {
        return Ok(IpcReply::Failed(denied));
    }
    let out = crate::ipc::blocking(app, move |app| {
        let ctx = app.state::<AppContext>();
        let user_data = ctx.paths().user_data.clone();
        BackupUsageReply::ok(backup_usage_of(&user_data, backup_quota_cap(&ctx)))
    })
    .await?;
    Ok(IpcReply::Data(out))
}

/// `delete-backups` 的入参 `names`：必须是字符串数组（可空），否则 `None`（回 `invalid`）。
pub(crate) fn parse_backup_names(names: Option<&Value>) -> Option<Vec<String>> {
    names?
        .as_array()?
        .iter()
        .map(|v| v.as_str().map(str::to_owned))
        .collect()
}

/// 通道 `delete-backups`（只限主窗，入参 `{ names: string[] }`）：删用户勾选的备份包，删完重新统计。
#[tauri::command]
pub async fn delete_backups(
    app: AppHandle,
    window: Window,
    names: Option<Value>,
) -> Result<IpcReply<DeleteBackupsReply>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "delete-backups") {
        return Ok(IpcReply::Failed(denied));
    }
    let Some(names) = parse_backup_names(names.as_ref()) else {
        return Ok(IpcReply::Data(DeleteBackupsReply::failed(
            IpcErrorCode::Invalid,
        )));
    };
    let out = crate::ipc::blocking(app, move |app| {
        let ctx = app.state::<AppContext>();
        let user_data = ctx.paths().user_data.clone();
        delete_backups_blocking(&user_data, &names, backup_quota_cap(&ctx))
    })
    .await
    .unwrap_or_else(|()| DeleteBackupsReply::failed(IpcErrorCode::Write));
    Ok(IpcReply::Data(out))
}

/// `delete-backups` 的落盘那一半（无 `AppHandle`，便于单测）：任一包名被 hm-data 拒绝（空 / 含路径分隔符或 `..` /
/// 不在当下清单，一个都没删）回 `invalid` + 短因；个别包 I/O 失败 hm-data 跳过、`deleted` 只含删成的；其余报错回 `write`。
pub(crate) fn delete_backups_blocking(
    user_data: &std::path::Path,
    names: &[String],
    cap_bytes: u64,
) -> DeleteBackupsReply {
    match hm_data::fs::backup_quota::delete_backup_packages(user_data, names) {
        Ok(deleted) => {
            tracing::info!("[backup-quota] 用户删除备份包 {deleted:?}");
            DeleteBackupsReply::deleted(deleted, backup_usage_of(user_data, cap_bytes))
        }
        Err(e) => {
            tracing::warn!("[backup-quota] 删除备份包失败：{e}");
            let code = if matches!(e, hm_data::fs::FsError::BackupNameRejected { .. }) {
                IpcErrorCode::Invalid
            } else {
                IpcErrorCode::Write
            };
            DeleteBackupsReply::failed(code)
                .with_reason(hm_domain::status_page::err_text(&e.host_error()))
        }
    }
}

/// 通道 `restore-data`：preview 选包并复制校验；confirm 消费已校验副本后排期重启；cancel 只丢弃预览。
/// 旧调用没有 action 时只预览。preClear 只在选择时解析一次，确认不会重新查找最新备份。
#[tauri::command]
pub async fn restore_data(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
    opts: Option<Value>,
) -> Result<RestoreDataReply, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "restore-data") {
        return Ok(denied.into());
    }
    let Some(opts) = validate::parse_restore_opts(opts.as_ref()) else {
        return Ok(RestoreDataReply::failed(IpcErrorCode::Invalid));
    };
    let pending = ctx.with_restore(|state| begin_restore(state, opts.action));
    let pending = match pending {
        Ok(pending) => pending,
        Err(error) => return Ok(RestoreDataReply::failed(error)),
    };
    let out = match opts.action {
        RestoreDataAction::Preview => {
            // 渲染页重载后重新展示同一份副本，用户仍能确认或取消，不再卡在 busy。
            if let Some(prepared) = pending {
                let reply = RestoreDataReply::prepared(prepared.preview().clone());
                ctx.with_restore(|state| *state = RestoreState::Ready(prepared));
                return Ok(reply);
            }
            let user_data = ctx.paths().user_data.clone();
            let dir = if opts.pre_clear {
                hm_data::fs::backup::latest_pre_clear_backup(&user_data)
            } else {
                let start = hm_data::fs::backup::backup_restore_start_dir(&user_data);
                pick_folder_from(&app, Some(&start)).await
            };
            let Some(dir) = dir else {
                ctx.with_restore(|state| *state = RestoreState::Idle);
                return Ok(RestoreDataReply::failed(if opts.pre_clear {
                    IpcErrorCode::Empty
                } else {
                    IpcErrorCode::Cancel
                }));
            };
            let prepared = crate::supervise::blocking_logged("[restore] 准备预览", move || {
                prepare_restore_blocking(&dir, &user_data)
            })
            .await
            .unwrap_or_else(|| Err(Box::new(RestoreDataReply::failed(IpcErrorCode::Write))));
            match prepared {
                Ok(prepared) => {
                    let reply = RestoreDataReply::prepared(prepared.preview().clone());
                    ctx.with_restore(|state| *state = RestoreState::Ready(Box::new(prepared)));
                    reply
                }
                Err(reply) => {
                    ctx.with_restore(|state| *state = RestoreState::Idle);
                    *reply
                }
            }
        }
        RestoreDataAction::Confirm => {
            let Some(prepared) = pending else {
                return Ok(RestoreDataReply::failed(IpcErrorCode::NotPrepared));
            };
            let reply = crate::supervise::blocking_logged("[restore] 暂存备份", move || {
                confirm_restore_blocking(*prepared)
            })
            .await
            .unwrap_or_else(|| RestoreDataReply::failed(IpcErrorCode::Write));
            if !reply.ok {
                ctx.with_restore(|state| *state = RestoreState::Idle);
            }
            reply
        }
        RestoreDataAction::Cancel => {
            let result = crate::supervise::blocking_logged("[restore] 丢弃预览", move || {
                pending.map_or(Ok(()), |prepared| prepared.cancel())
            })
            .await;
            ctx.with_restore(|state| *state = RestoreState::Idle);
            match result {
                Some(Ok(())) => RestoreDataReply::cancelled(),
                Some(Err(error)) => restore_write_failed(&error),
                None => RestoreDataReply::failed(IpcErrorCode::Write),
            }
        }
    };
    if out.restarting == Some(true) {
        let handle = app.clone();
        schedule_restore_restart(
            std::time::Duration::from_millis(RESTORE_RESTART_DELAY_MS),
            // 用户裁定 2026-11-07：恢复备份后的重启也接重启看门狗——必须走
            // `restart_guard::request_restart`（先起看门狗再 `request_restart`），不得改回裸
            // `handle.request_restart()`：事件循环没收到退出请求 / 清理卡住时就没有新进程，用户看到
            // 「即将重启」却一直停在旧数据上。看门狗限时落盘写的仍是旧目录（暂存槽与 `.restore-pending.json`
            // 只由 `stage_restore` 写、`apply_pending_restore` 消费），自行拉起的新进程先等本进程退出，再在
            // 任何 store 打开之前换入（`app::boot` 第 1.5 步）。这一行胶水在 MockRuntime 上跑不了
            // （`request_exit` 未实现、看门狗会拉起 / 结束测试进程），排期本身由 `schedule_restore_restart` 的用例钉住。
            move |reason| crate::restart_guard::request_restart(&handle, reason),
        );
    }
    Ok(out)
}

/// 暂存成功后排期整应用重启（`restore-data` 确认成功那一支的可测主体，形状同 `app::settle_then_exit`）。
///
/// 先让这次回复回到渲染层（toast「即将重启」）：等满 `delay` 才经 `restart` 发起，原因串固定为 `restore-data`
/// （`[shutdown] 发起整应用重启（restore-data）` 那一行日志）。生产的 `restart` 是
/// [`crate::restart_guard::request_restart`]（见 [`restore_data`] 末尾）；退出流程照常 flush——写的是旧目录，
/// 换入在下次启动 store 打开之前。
fn schedule_restore_restart(
    delay: std::time::Duration,
    restart: impl FnOnce(&str) + Send + 'static,
) {
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(delay).await;
        tracing::warn!("[restore] 备份已暂存，重启以换入");
        restart("restore-data");
    });
}

/// 在短锁内领取操作；Ready 的副本移出后才可做磁盘 IO。
fn begin_restore(
    state: &mut RestoreState,
    action: RestoreDataAction,
) -> Result<Option<Box<hm_data::fs::restore::PreparedRestore>>, IpcErrorCode> {
    match (action, &*state) {
        (RestoreDataAction::Preview, RestoreState::Idle) => {
            *state = RestoreState::Preparing;
            Ok(None)
        }
        (_, RestoreState::Ready(_)) => {
            let RestoreState::Ready(prepared) = std::mem::replace(state, RestoreState::Committing)
            else {
                unreachable!()
            };
            Ok(Some(prepared))
        }
        (RestoreDataAction::Cancel, RestoreState::Idle) => {
            *state = RestoreState::Committing;
            Ok(None)
        }
        (RestoreDataAction::Confirm, RestoreState::Idle) => Err(IpcErrorCode::NotPrepared),
        _ => Err(IpcErrorCode::Busy),
    }
}

/// 暂存成功到自动重启之间留给渲染层显示 toast 的时间。
const RESTORE_RESTART_DELAY_MS: u64 = 1_500;

/// 原生选择器之后的复制与校验；成功只保留未排期副本。
fn prepare_restore_blocking(
    dir: &std::path::Path,
    user_data: &std::path::Path,
) -> Result<hm_data::fs::restore::PreparedRestore, Box<RestoreDataReply>> {
    match hm_data::fs::restore::prepare_restore(
        &hm_data::fs::backup::BACKUP_USER_DATA_FILES,
        dir,
        user_data,
        &hm_data::restore_checks::body_checkers(),
    ) {
        Ok(None) => Err(Box::new(RestoreDataReply::failed(IpcErrorCode::Empty))),
        Ok(Some(prepared)) => Ok(prepared),
        Err(hm_data::fs::FsError::BackupInvalid(defect)) => {
            tracing::warn!("[restore] 备份校验未通过，未做任何更改：{defect}");
            Err(Box::new(restore_invalid(&defect)))
        }
        Err(e) => {
            tracing::warn!("[restore] 失败：{e}");
            Err(Box::new(restore_write_failed(&e)))
        }
    }
}

fn confirm_restore_blocking(prepared: hm_data::fs::restore::PreparedRestore) -> RestoreDataReply {
    let legacy_pending = prepared.preview().legacy_pending_set_aside;
    match hm_data::fs::restore::stage_restore(prepared) {
        Ok(mut names) => {
            if legacy_pending == Some(true) {
                names.retain(|name| name != hm_data::matches::pending::PENDING_MATCHES_FILE);
                tracing::warn!("[restore] 旧待重投文件已暂存，等重启留底");
            }
            tracing::warn!(
                "[restore] 已确认可加载的备份 {} 项，等重启换入",
                names.len()
            );
            let mut reply = RestoreDataReply::staged(names);
            reply.legacy_pending_set_aside = legacy_pending;
            reply
        }
        Err(error) => restore_write_failed(&error),
    }
}

/// 备份没通过恢复前校验的回包：`{ ok: false, error: "invalid", reason }`——`reason` 是缺陷类别的键
/// `restore.defect.*`，带得出问题文件名的给 `{file}`（原样文本）；摘要 / 解析错误等细节只进日志（上面那条 warn）。
/// 校验发生在预览副本中，不通过时只清预览，当前数据与此前已确认的恢复计划都不动。
fn restore_invalid(defect: &hm_data::fs::backup_verify::BackupDefect) -> RestoreDataReply {
    use hm_contract::presentation::UiText;
    use hm_data::fs::backup_verify::BackupDefect;
    let with_file = |key: &str, file: &str| UiText::with_vars(key, [("file", UiText::raw(file))]);
    let reason = match defect {
        BackupDefect::Manifest { .. } => UiText::key("restore.defect.manifest"),
        BackupDefect::Missing { file } => with_file("restore.defect.missing", file),
        BackupDefect::Mismatch { file, .. } => with_file("restore.defect.mismatch", file),
        BackupDefect::Body { file, .. } => with_file("restore.defect.body", file),
    };
    RestoreDataReply::failed(IpcErrorCode::Invalid).with_reason(reason)
}

/// 暂存失败的回包：`{ ok: false, error: "write", reason }`——`reason` 是按 IO 错误类别写的短因
/// （`status_page::err_text`：权限 / 占用 / 磁盘 / 文件缺失…，判不出的按原文兜底）。
fn restore_write_failed(e: &hm_data::fs::FsError) -> RestoreDataReply {
    RestoreDataReply::failed(IpcErrorCode::Write)
        .with_reason(hm_domain::status_page::err_text(&e.host_error()))
}

/// 通道 `clear-matches`：清除全部战绩（先备份后清空，ROADMAP Q1）。
///
/// 二次确认只在渲染层的 `<dialog class="hm-modal">` 里做；这里再弹一个
/// 原生框，用户点一次按钮要连着确认两遍，两遍的措辞还几乎一样。恢复同样由应用内预览框确认。
#[tauri::command]
pub async fn clear_matches(
    app: AppHandle,
    window: Window,
    ctx: State<'_, AppContext>,
) -> Result<IpcReply<ClearMatchesReply>, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "clear-matches") {
        return Ok(IpcReply::Failed(denied));
    }
    let user_data = ctx.paths().user_data.clone();
    let cap = backup_quota_cap(&ctx);
    let out = crate::drain::clear_matches(&app).await;
    if out.undo_backup.is_some() {
        // 用户 2026-10-11 裁定（备份占用上限）：清除前备份发布后清理较旧的自动备份（每类留最新一份，刚发布的这份不动）
        crate::supervise::blocking_logged(
            "[backup-quota] clear：清理较旧的自动备份",
            move || {
                enforce_backup_quota_logged(&user_data, cap, "clear");
            },
        )
        .await;
    }
    Ok(IpcReply::Data(clear_matches_reply(out)))
}

/// hm-data 的清除结果 → 契约回包 [`ClearMatchesReply`]：字段逐个搬、键序同原 `serde_json::to_value(out)`。
/// 失败原因换成错误码（`backup` / `write` / `flush`）；路径转成字符串（原先经 serde 的 `Path` 序列化，合法 UTF-8
/// 时同字节）。
pub(crate) fn clear_matches_reply(
    out: hm_data::matches::clear::ClearMatchesResult,
) -> ClearMatchesReply {
    use hm_data::matches::clear::ClearMatchesError;
    let path_text = |p: std::path::PathBuf| p.to_string_lossy().into_owned();
    ClearMatchesReply {
        ok: out.ok,
        cleared: out.cleared,
        error: out.error.map(|e| {
            String::from(match e {
                ClearMatchesError::Backup => IpcErrorCode::Backup,
                ClearMatchesError::Write => IpcErrorCode::Write,
                ClearMatchesError::Flush => IpcErrorCode::Flush,
            })
        }),
        backup_path: out.backup_path.map(path_text),
        backups: out
            .backups
            .map(|list| list.into_iter().map(path_text).collect()),
        steps: out.steps,
        detail: out.detail,
        undo_backup: out.undo_backup.map(path_text),
    }
}

/// 通道 `export-diagnostics`：日志 + 脱敏设置 + 环境说明，用户选目录后落一个文件夹。
#[tauri::command]
pub async fn export_diagnostics(
    app: AppHandle,
    window: Window,
) -> Result<DiagnosticsExportReply, ()> {
    if let Some(denied) = crate::ipc::deny_reply(window.label(), "export-diagnostics") {
        return Ok(denied.into());
    }
    let Some(dir) = pick_folder(&app).await else {
        return Ok(DiagnosticsExportReply::failed(IpcErrorCode::Cancel));
    };
    // 打包日志 / 快照要读写不少文件，放阻塞线程池
    crate::ipc::blocking(app, move |app| crate::diagnostics::export(&app, &dir)).await
}

#[cfg(test)]
#[path = "data_tests.rs"]
mod tests;

/// 备份占用上限（用户 2026-10-11 裁定）：入参校验、回包形状（上限换算的用例随函数在 `stores::backup_quota`）。清点 / 清理本身的用例在 hm-data。
#[cfg(test)]
#[path = "data_quota_tests.rs"]
mod quota_tests;
