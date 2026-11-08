//! 战绩 / 竞技场 / 备份导出（TS `registerMatchIpc` + `registerArenaIpc` + `registerExportIpc`）。
//!
//! 存储层是 [`crate::stores::Stores`]。命令体一律在 `Ctx` 锁**之外**
//! 调存储（`Ctx` 锁内禁止 IO，见 [`crate::context`] 的锁约定）。
//!
//! # 返回形状：不是所有命令都有 `{ok,error}` 信封
//!
//! 逐条对照 `mainIpcHandlers.ts`，下面几条**返回裸数据**，加信封会让既有 UI 分支全走错（越权时才是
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
//! （`hm_contract::ipc`，WASM 批 0 ①，IR2-A-04），线上字节与原手拼相同（本模块用例对拍）。
//!
//! 带文件对话框的几条统一走 [`crate::ipc::dialog`]，取消一律 `{ ok: false, error: "cancel" }`。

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
use hm_core::types::MatchSummary;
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

/// 主播模式的对手名替换文案（TS `streamerMaskLabels().opponent`）。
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

/// 通道 `get-match-page`：分页 + 游标（R-28）。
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
/// 摘要本体 + 宿主派生的展示投影（WASM 批 1 分享图数字；批 2 段位折线 / MMR 曲线 / 月度趋势 / 筛选选项 /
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
/// 的数据源（r6-archive，IR2-D-05 / C2-11）。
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
/// `months` 只算非战棋（IR-H2-04③），其余字段由这两项派生，形状由契约类型定义（IR2-C-05 一类收口）。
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

/// 按战绩键取一条整记录：活动集优先，查不到再查归档（IR-E-09）。
///
/// 「含归档」范围里展开的归档行也有「导入对手卡组」「导出回放」——两者只读这一条；旧实现只在
/// 活动集（`m.list()`）里找，归档行必然回 notFound。
pub(crate) fn find_match_record(
    stores: &crate::stores::Stores,
    key: &str,
) -> Option<hm_core::types::MatchRecord> {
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
/// 它随侧车每帧变，不进记忆化的轮次行，在这里按需附加（TS `arenaCurrentOffer`，M-08）。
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
    let mut offer: Option<Option<hm_core::types::ArenaOfferVM>> = None;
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
    // AR-01：读战绩 + 生成 CSV + 写盘在阻塞线程池里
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

/// 导出 CSV 的正文（IR2-H-11）：matches 锁内只取活动集快照与归档字节范围，归档读取（1 万条约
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
    let mut rows: Vec<hm_core::types::MatchRecord> = all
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
    // 先读 Ctx 再拿 Matches 锁，维持全局锁顺序；反过来会与 build_state 形成 ABBA。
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
    // AR-01：查战绩在阻塞线程池里（`Ctx` 锁 + matches 锁）
    let lookup_key = key.clone();
    let found = crate::supervise::blocking_logged("[export] 查找待导出的对局", {
        let app = app.clone();
        move || {
            let ctx = app.state::<AppContext>();
            // 与 CSV 相同，先读 Ctx 再拿 Matches 锁，避免与状态构建路径形成反向锁序。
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
        "exportedAt": crate::logging::now_ms(),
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
/// 复制对位 TS `clipboard.writeImage`（M1）：PNG 经 tauri `image-png` 特性解码，Windows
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
    let name = validate::share_png_default_name(&crate::logging::iso_ms(crate::logging::now_ms()));
    let Some(path) = pick_save_file(&app, &name, "PNG", &["png"]).await else {
        return Ok(IpcSavedPath::failure(IpcErrorCode::Cancel));
    };
    crate::ipc::blocking(app, move |app| {
        match hm_data::fs::write_file_atomic(&path, &png, hm_data::fs::AtomicWriteOptions::fast()) {
            // 先落盘后复制：落盘失败就不碰剪贴板
            Ok(()) => share_saved_reply(&path, copy_share_image(&app, &png)),
            Err(e) => {
                tracing::warn!("[share] 保存失败：{e}");
                // TS 这一条的兜底码是 'error' 而不是 'write'
                IpcSavedPath::failure(IpcErrorCode::Error)
            }
        }
    })
    .await
}

/// 分享图已落盘、但没能复制进剪贴板时，成功回包上附带的标记（不是失败码，`ok` 仍为 `true`）。
const SHARE_CLIPBOARD_FAILED: &str = "clipboard";

/// 分享图落盘成功的回包：`{ ok: true, path }`；没复制进剪贴板时另带 `error: "clipboard"`（M1）。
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

/// 把分享图写进系统剪贴板（TS `clipboard.writeImage`）：写成回 `true`；解码或写入失败只记 warn。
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
/// `includeReplays`（审阅 A03 跟进，设置页「备份包含回放片段」复选框）：缺省带回放片段整树，严格 `false` 才不带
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
    // AR-01：冲刷（设置 / 存储写盘）与复制都在阻塞线程池里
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

/// `backup-data` 设置冲刷之后的业务体（便于用真存储测）：先冲刷存储（失败即 `write`，B4-10），
/// 再在各自的锁内复制（B4-03）。成功 `{ ok: true, copied, path }`（整树里有没跟随的链接时追加 `skippedLinks`），
/// 失败 `{ ok: false, copied: [], error: "write" }`。
/// `include_replays = false` 不带回放片段整树（审阅 A03 跟进）。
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

/// [`run_backup`] 可选不带回放片段（`includeReplays: false`，审阅 A03 跟进）。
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
    let now = crate::logging::now_ms();
    let iso = crate::logging::iso_ms(now);
    // 审阅 A03：缺省含回放片段；设置页「备份包含回放片段」取消勾选时 `includeReplays: false` 只带皮肤树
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
            // 用户裁定 2026-11-07（round-14 §14.3 第 7 条）：恢复备份后的重启也接重启看门狗——必须走
            // `restart_guard::request_restart`（先起看门狗再 `request_restart`，wp18 S-1），不得改回裸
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
    match hm_data::fs::restore::stage_restore(prepared) {
        Ok(names) => {
            tracing::warn!("[restore] 已确认备份 {} 项，等重启换入", names.len());
            RestoreDataReply::staged(names)
        }
        Err(error) => restore_write_failed(&error),
    }
}

/// 备份没通过恢复前校验的回包（审阅 A01）：`{ ok: false, error: "invalid", reason }`——`reason` 是缺陷类别的键
/// `restore.defect.*`，带得出问题文件名的给 `{file}`（原样文本）；摘要 / 解析错误等细节只进日志（上面那条 warn）。
/// 校验发生在预览副本中，不通过时只清预览，当前数据与此前已确认的恢复计划都不动。
fn restore_invalid(defect: &hm_data::fs::backup_verify::BackupDefect) -> RestoreDataReply {
    use hm_core::types::UiText;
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
/// （`status_page::err_text`：权限 / 占用 / 磁盘 / 文件缺失…，判不出的按原文兜底）。r13，b2-09。
fn restore_write_failed(e: &hm_data::fs::FsError) -> RestoreDataReply {
    RestoreDataReply::failed(IpcErrorCode::Write)
        .with_reason(hm_domain::status_page::err_text(&e.host_error()))
}

/// 通道 `clear-matches`：清除全部战绩（先备份后清空，M-01 / Q1a）。
///
/// 二次确认只在渲染层的 `<dialog class="hm-modal">` 里做（UI 规范 §4.3）；这里再弹一个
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

/// 通道 `export-diagnostics`：日志 + 脱敏设置 + 环境说明，用户选目录后落一个文件夹（M1）。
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
    // AR-01：打包日志 / 快照要读写不少文件，放阻塞线程池
    crate::ipc::blocking(app, move |app| crate::diagnostics::export(&app, &dir)).await
}

#[cfg(test)]
mod tests {
    use super::{
        decode_base64, decode_share_png, filter_of, find_match_record, png_size, run_backup,
        run_backup_replays, share_saved_reply,
    };
    use crate::stores::{test_stores, Stores};
    use hm_contract::ipc::{
        ArchiveSummaryReply, ArenaModeSetResult, BackupDataReply, ClearMatchesReply, IpcErrorCode,
        IpcReply, IpcSavedPath, MatchPageReply, RestoreDataReply,
    };
    use hm_domain::ipc_validate as validate;
    use serde_json::json;

    #[cfg(windows)]
    #[test]
    fn backup_rejects_readable_but_write_locked_settings_then_retries() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().expect("临时目录");
        let ctx = crate::context::test_context(dir.path());
        let file = &ctx.paths().settings_file;
        let original = std::fs::read(file).expect("原设置");
        let geometry = json!({"x": 31, "y": 47, "anchor": {"h": "left", "x": 0.25, "y": 0.5}});
        let patch = json!({"overlayPosDeck": geometry});
        ctx.with_settings_mut(|c| {
            c.settings.set_deferred(patch.as_object().expect("补丁"));
        });
        // FILE_SHARE_READ：备份仍能读取旧文件，但原子替换被文件锁拒绝。
        let lock = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(file)
            .expect("只允许共享读取");
        let denied = super::backup_context_reply(&ctx, false);
        assert!(!denied.ok, "设置未写出时不能发布成功备份：{denied:?}");
        assert_eq!(denied.error.as_deref(), Some("write"));
        assert!(denied.copied.is_empty());
        assert!(denied.path.is_none());
        assert_eq!(std::fs::read(file).expect("旧文件仍可读"), original);
        assert!(!hm_data::fs::backup::backups_dir(dir.path()).exists());
        assert!(ctx.read_settings(|c| c.settings.deferred_pending()));
        drop(lock);

        // 没有新的设置操作；再次备份先重试 Flush，再复制最新设置。
        let saved = super::backup_context_reply(&ctx, false);
        assert!(saved.ok, "解除文件锁后应可重试：{saved:?}");
        let destination = std::path::PathBuf::from(saved.path.expect("备份路径"));
        let settings: serde_json::Value = serde_json::from_slice(
            &std::fs::read(destination.join("settings.json")).expect("备份设置"),
        )
        .expect("JSON");
        assert_eq!(settings["overlayPosDeck"], geometry);
        assert!(!ctx.read_settings(|c| c.settings.deferred_pending()));
    }

    /// M1：分享图落盘成功即成功形状；没复制进剪贴板只多一个 `error: "clipboard"` 附注，`ok` / `path` 不变。
    #[test]
    fn share_saved_reply_marks_clipboard_failure_only() {
        let path = std::path::Path::new("/tmp/hm-share.png");
        assert_eq!(
            wire(&share_saved_reply(path, true)),
            json!({ "ok": true, "path": "/tmp/hm-share.png" })
        );
        assert_eq!(
            wire(&share_saved_reply(path, false)),
            json!({ "ok": true, "path": "/tmp/hm-share.png", "error": "clipboard" })
        );
    }

    /// 回包的线上形状（命令经 Tauri 序列化出去的就是它）。
    fn wire<T: serde::Serialize>(x: &T) -> serde_json::Value {
        serde_json::to_value(x).expect("序列化")
    }

    /// 线上字节（键序敏感）。
    fn wire_text<T: serde::Serialize>(x: &T) -> String {
        serde_json::to_string(x).expect("序列化")
    }

    fn keys(v: &serde_json::Value) -> Vec<&str> {
        v.as_object()
            .expect("对象")
            .keys()
            .map(String::as_str)
            .collect()
    }

    /// `get-match-page` 的线上形状（回包类型化后照旧按 JSON 断言）。
    fn match_page_payload(
        s: &Stores,
        q: &validate::MatchPageQuery,
        include_archived: bool,
        mask: Option<&str>,
    ) -> serde_json::Value {
        wire(&super::match_page_payload(s, q, include_archived, mask))
    }

    /// `get-archive-summary` 的线上形状。
    fn archive_summary_payload(s: &Stores) -> serde_json::Value {
        wire(&super::archive_summary_payload(s))
    }

    /// `restore-data` 落盘那一半的线上形状。
    fn restore_staged(dir: &std::path::Path, user_data: &std::path::Path) -> serde_json::Value {
        wire(&restore_backup_blocking(dir, user_data))
    }

    /// 既有恢复/回滚用例先预览再确认，两步均走生产实现。
    fn restore_backup_blocking(
        dir: &std::path::Path,
        user_data: &std::path::Path,
    ) -> RestoreDataReply {
        match super::prepare_restore_blocking(dir, user_data) {
            Ok(prepared) => super::confirm_restore_blocking(prepared),
            Err(reply) => *reply,
        }
    }

    fn record(ts: i64, result: &str, opp: &str) -> serde_json::Value {
        json!({
            "ts": ts,
            "result": result,
            "gameType": "GT_RANKED",
            "myClass": "MAGE",
            "oppClass": "DRUID",
            "oppName": opp,
            "formatType": "FT_STANDARD",
            "sourceKey": format!("test:{ts}"),
        })
    }

    fn seeded(dir: &std::path::Path) -> std::sync::Arc<Stores> {
        let s = test_stores(dir);
        assert!(
            s.on_match(&record(1_700_000_000_000, "WON", "Alice#1"), false)
                .appended
        );
        assert!(
            s.on_match(&record(1_700_000_060_000, "LOST", "Bob#2"), false)
                .appended
        );
        s
    }

    /// 分页形状：`{ total, records[recordKey], archived }`；`archived` 只在不含归档时出现。
    #[test]
    fn match_page_shape_matches_ts() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let q = validate::parse_match_page_query(None);
        let page = match_page_payload(&s, &q, false, None);
        assert_eq!(page["total"], json!(2));
        let rows = page["records"].as_array().expect("records");
        assert_eq!(rows.len(), 2);
        assert!(rows[0]["recordKey"].as_str().is_some_and(|k| !k.is_empty()));
        assert!(page.get("archived").is_some(), "不含归档时必须给归档局数");

        let all = match_page_payload(
            &s,
            &validate::parse_match_page_query(Some(&json!({ "includeArchived": true }))),
            true,
            None,
        );
        assert!(all.get("archived").is_none(), "含归档时不下发 archived");
    }

    /// IR-E-09：「含归档」时归档行带 `archived: true`（活动集的行、不含归档的分页都不带）；
    /// 导入对手卡组 / 导出回放共用的按键查找能取到归档行（旧实现只查活动集，必回 notFound）。
    #[test]
    fn archived_rows_are_flagged_and_still_resolvable() {
        let dir = tempfile::tempdir().expect("临时目录");
        let old =
            hm_data::matches::sanitize_match_record(&record(1_600_000_000_000, "WON", "Old#1"))
                .expect("清洗");
        hm_data::matches::append_match_archive(
            &hm_data::matches::match_archive_path(&dir.path().join("matches.json")),
            &[old],
        )
        .expect("归档");
        let s = seeded(dir.path());
        let all = match_page_payload(
            &s,
            &validate::parse_match_page_query(Some(&json!({ "includeArchived": true }))),
            true,
            None,
        );
        let rows = all["records"].as_array().expect("records");
        assert_eq!(rows.len(), 3, "{all}");
        let archived: Vec<&serde_json::Value> = rows
            .iter()
            .filter(|r| r["archived"] == json!(true))
            .collect();
        assert_eq!(archived.len(), 1, "只有归档那一行带标记：{all}");
        assert_eq!(archived[0]["oppName"], json!("Old#1"));
        let key = archived[0]["recordKey"]
            .as_str()
            .expect("recordKey")
            .to_string();
        assert_eq!(
            find_match_record(&s, &key).map(|r| r.opp_name),
            Some(Some("Old#1".to_string())),
            "归档行按键取得到"
        );
        assert!(!s.with_matches(|m| m.set_note(&key, "x").unwrap_or(false)));

        let active = match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
        assert!(active["records"]
            .as_array()
            .expect("records")
            .iter()
            .all(|r| r.get("archived").is_none()));
    }

    /// IR-G1c-11：`myName` / `scenarioId` / `bgLastCombat` 照常落盘（R2），但渲染层零读者，不随分页下发。
    #[test]
    fn match_page_rows_drop_unread_persisted_fields() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        let mut rec = record(1_700_000_000_000, "WON", "Alice#1");
        rec["myName"] = json!("Me#1001");
        rec["scenarioId"] = json!(2);
        rec["bgLastCombat"] = json!({
            "mine": [{ "cardId": "BG_X", "atk": 2, "health": 3 }],
            "opp": [],
        });
        assert!(s.on_match(&rec, false).appended);
        let page = match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
        let row = &page["records"][0];
        for key in ["myName", "scenarioId", "bgLastCombat"] {
            assert!(row.get(key).is_none(), "{key} 不该随分页下发：{row}");
        }
        assert_eq!(row["oppName"], json!("Alice#1"), "其余字段照旧");
        let stored = s.with_matches(|m| m.list());
        assert_eq!(
            stored[0].my_name.as_deref(),
            Some("Me#1001"),
            "存储里照旧保留"
        );
        assert_eq!(stored[0].scenario_id, Some(2));
        assert!(stored[0].bg_last_combat.is_some());
    }

    /// 主播模式只改 `oppName`，`recordKey` 仍取自未脱敏记录。
    #[test]
    fn match_page_masking_keeps_record_key() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let q = validate::parse_match_page_query(None);
        let plain = match_page_payload(&s, &q, false, None);
        let masked = match_page_payload(&s, &q, false, Some("对手"));
        let plain_rows = plain["records"].as_array().expect("records");
        let masked_rows = masked["records"].as_array().expect("records");
        assert_eq!(masked_rows[0]["oppName"], json!("对手"));
        assert_ne!(plain_rows[0]["oppName"], json!("对手"));
        assert_eq!(masked_rows[0]["recordKey"], plain_rows[0]["recordKey"]);
    }

    /// 筛选逐字段接进 `MatchFilter`；空串 = 不筛。
    #[test]
    fn filter_maps_every_field() {
        let q = validate::parse_match_filter(Some(&json!({
            "gameType": "GT_RANKED",
            "myClass": "MAGE",
            "result": "WON",
            "oppName": " Alice ",
            "formatType": "FT_WILD",
            "month": "2026-09",
            "oppClass": "DRUID",
            "note": " 笔记 ",
            "coinPlay": "coin",
            "duration": "short",
            "rankTier": "diamond",
        })));
        let f = filter_of(&q);
        assert_eq!(f.game_type.as_deref(), Some("GT_RANKED"));
        assert_eq!(f.my_class.as_deref(), Some("MAGE"));
        assert_eq!(f.result.as_deref(), Some("WON"));
        assert_eq!(f.opp_name.as_deref(), Some("Alice"));
        assert_eq!(f.format_type.as_deref(), Some("FT_WILD"));
        assert_eq!(f.month.as_deref(), Some("2026-09"));
        assert_eq!(f.opp_class.as_deref(), Some("DRUID"));
        assert_eq!(f.note.as_deref(), Some("笔记"));
        assert_eq!(f.coin_play.as_deref(), Some("coin"));
        assert_eq!(f.duration.as_deref(), Some("short"));
        assert_eq!(f.rank_tier.as_deref(), Some("diamond"));
        assert!(filter_of(&validate::parse_match_filter(None)).is_empty());
        // 非字符串、白名单外、全空白一律不筛
        let junk = filter_of(&validate::parse_match_filter(Some(&json!({
            "gameType": 1, "myClass": null, "result": "won", "oppName": "   ",
            "formatType": [], "month": "2026-9", "oppClass": {}, "note": " ",
            "coinPlay": "first", "duration": "", "rankTier": "mythic",
        }))));
        assert!(junk.is_empty(), "{junk:?}");
    }

    /// 分页入参逐项接到存储：条数（夹紧、缺省）、偏移、排序（未知回落最新）、向前翻页游标与修订号、增量起点。
    #[test]
    fn match_page_query_fields_reach_the_store() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let page = |raw: serde_json::Value| {
            super::match_page_payload(
                &s,
                &validate::parse_match_page_query(Some(&raw)),
                false,
                None,
            )
        };
        let names = |p: &MatchPageReply| {
            p.records
                .iter()
                .map(|r| r.opp_name.clone().unwrap_or_default())
                .collect::<Vec<_>>()
        };
        assert_eq!(names(&page(json!({ "limit": 1 }))), ["Bob#2"]);
        assert_eq!(names(&page(json!({ "limit": 0 }))), ["Bob#2"]);
        assert_eq!(names(&page(json!({ "limit": "x" }))), ["Alice#1", "Bob#2"]);
        assert_eq!(
            names(&page(json!({ "offset": 1, "limit": 1 }))),
            ["Alice#1"]
        );
        assert_eq!(
            names(&page(json!({ "sort": "oldest", "limit": 1 }))),
            ["Alice#1"]
        );
        assert_eq!(
            names(&page(json!({ "sort": "bogus", "limit": 1 }))),
            ["Bob#2"]
        );
        let first = page(json!({ "limit": 1 }));
        let bob = first.records[0].record_key.clone();
        let older = page(json!({ "limit": 5, "before": bob, "baseRevision": first.revision }));
        assert!(!older.reset);
        assert_eq!(names(&older), ["Alice#1"]);
        let stale = page(json!({ "limit": 5, "before": bob, "baseRevision": first.revision + 1 }));
        assert!(stale.reset, "跨版本翻页同包回首页");
        assert_eq!(names(&stale), ["Alice#1", "Bob#2"]);
        assert!(
            s.on_match(&record(1_700_000_120_000, "WON", "Cat#3"), false)
                .appended
        );
        let delta = page(json!({ "limit": 1, "sinceRevision": first.revision, "oldestKey": bob }));
        assert!(!delta.reset);
        assert_eq!(names(&delta), ["Cat#3"]);
    }

    /// 筛选真的作用到分页上。
    #[test]
    fn match_page_applies_filter() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let q = validate::parse_match_page_query(Some(&json!({ "result": "WON" })));
        let page = match_page_payload(&s, &q, false, None);
        assert_eq!(page["total"], json!(1));
    }

    #[test]
    fn archive_summary_is_bare_total_and_months() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let out = archive_summary_payload(&s);
        assert_eq!(out["total"], json!(0));
        assert!(out["months"].is_object());
        assert!(out.get("ok").is_none(), "这一条没有 ok 信封");
        // r6-archive：没有归档时派生字段照给 0、月份范围缺省
        assert_eq!(out["nonBgTotal"], json!(0));
        assert_eq!(out["bgTotal"], json!(0));
        assert!(
            out.get("firstMonth").is_none() && out.get("lastMonth").is_none(),
            "{out}"
        );
    }

    /// 往归档文件里追加几局（清洗后写 JSONL，与滚动归档同一个写入口）。
    fn archive(dir: &std::path::Path, rows: &[serde_json::Value]) {
        let recs: Vec<_> = rows
            .iter()
            .map(|r| hm_data::matches::sanitize_match_record(r).expect("清洗"))
            .collect();
        hm_data::matches::append_match_archive(
            &hm_data::matches::match_archive_path(&dir.join("matches.json")),
            &recs,
        )
        .expect("归档");
    }

    /// 一局战棋（单人 / Duo 按 `game_type` 区分）。
    fn bg_record(ts: i64, game_type: &str, place: i64) -> serde_json::Value {
        let result = if place <= 4 { "WON" } else { "LOST" };
        json!({
            "ts": ts,
            "result": result,
            "gameType": game_type,
            "bgPlace": place,
            "sourceKey": format!("bg:{ts}"),
        })
    }

    /// r6-archive（IR2-D-05 / C2-11，回包契约化 IR2-C-05 一类）：`get-archive-summary` 回
    /// `ArchiveSummaryReply`——原有 `total`（含战棋）/ `months`（只算非战棋，升序）不变，另给非战棋 /
    /// 战棋局数与非战棋的月份范围；只有战棋归档时 `months` 为空、范围缺省。月中 12:00 UTC 的时间戳在
    /// 任何时区都落在同一个自然月。
    #[test]
    fn archive_summary_reply_splits_battlegrounds_and_gives_month_range() {
        const DEC: i64 = 1_765_800_000_000; // 2025-12-15T12:00:00Z
        const JAN: i64 = 1_768_478_400_000; // 2026-01-15T12:00:00Z
        const FEB: i64 = 1_771_156_800_000; // 2026-02-15T12:00:00Z
        const MIN: i64 = 60_000;

        // ① 混合归档：天梯 / 平局 / 单人战棋 / Duo 战棋，二月只有战棋
        let dir = tempfile::tempdir().expect("临时目录");
        archive(
            dir.path(),
            &[
                record(JAN, "WON", "A#1"),
                record(JAN + MIN, "LOST", "B#2"),
                record(DEC, "TIED", "C#3"),
                bg_record(JAN + 2 * MIN, "GT_BATTLEGROUNDS", 2),
                bg_record(FEB, "GT_BATTLEGROUNDS_DUO", 3),
            ],
        );
        let s = seeded(dir.path());
        let out = archive_summary_payload(&s);
        assert!(out.get("ok").is_none(), "裸回包，没有 ok 信封：{out}");
        assert_eq!(out["total"], json!(5), "total 含战棋：{out}");
        assert_eq!(out["nonBgTotal"], json!(3));
        assert_eq!(out["bgTotal"], json!(2));
        assert_eq!(
            out["months"],
            json!({
                "2025-12": { "w": 0, "l": 0, "tied": 1, "total": 1 },
                "2026-01": { "w": 1, "l": 1, "tied": 0, "total": 2 },
            }),
            "months 只算非战棋，只打了战棋的二月不出现：{out}"
        );
        let month_keys: Vec<&str> = out["months"]
            .as_object()
            .expect("months")
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(month_keys, vec!["2025-12", "2026-01"], "月份升序");
        assert_eq!(out["firstMonth"], json!("2025-12"));
        assert_eq!(out["lastMonth"], json!("2026-01"));
        // r10 补缺：总胜率（1 胜 1 负 1 平 → 50%）、胜负平合计、按月横条新 → 旧
        assert_eq!(out["rate"], json!(50));
        assert_eq!(
            out["nonBgWl"],
            json!({ "w": 1, "l": 1, "tied": 1, "total": 3 })
        );
        let month_rows: Vec<&str> = out["monthRows"]
            .as_array()
            .expect("monthRows")
            .iter()
            .filter_map(|r| r["key"].as_str())
            .collect();
        assert_eq!(month_rows, vec!["2026-01", "2025-12"], "按月条新 → 旧");
        assert_eq!(out["monthRows"][0]["rateTone"], json!("wr-mid"));
        // 与「含归档」范围、分页回报的归档局数同口径（不含归档的分页带 archived）
        let page = match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
        assert_eq!(page["archived"], out["total"]);
        // 形状由契约类型定义：能按 ArchiveSummaryReply 反序列化回来
        let typed: hm_contract::ipc::ArchiveSummaryReply =
            serde_json::from_value(out.clone()).expect("契约形状");
        assert_eq!(typed.bg_total, 2);

        // ② 只有战棋归档：months 为空、范围缺省，全部记作战棋
        let dir = tempfile::tempdir().expect("临时目录");
        archive(
            dir.path(),
            &[
                bg_record(JAN, "GT_BATTLEGROUNDS", 5),
                bg_record(FEB, "GT_BATTLEGROUNDS", 1),
            ],
        );
        let s = seeded(dir.path());
        let out = archive_summary_payload(&s);
        assert_eq!(out["total"], json!(2));
        assert_eq!(out["nonBgTotal"], json!(0));
        assert_eq!(out["bgTotal"], json!(2));
        assert_eq!(out["months"], json!({}));
        assert!(
            out.get("firstMonth").is_none() && out.get("lastMonth").is_none(),
            "索引不记战棋的月份，只有战棋时不给范围：{out}"
        );
        assert!(out.get("rate").is_none(), "没有决出局：不给胜率：{out}");
        assert_eq!(out["monthRows"], json!([]));
    }

    /// 备注写入与查不到的区别（裸 bool）。
    #[test]
    fn set_note_returns_bare_bool_semantics() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let key = s.with_matches(|m| hm_data::matches::record::match_record_key(&m.list()[0]));
        let before = s.matches_revision();
        assert!(s.with_matches(|m| m.set_note(&key, "笔记").unwrap_or(false)));
        assert!(s.matches_revision() > before, "备注与列表广播版本同源");
        assert!(!s.with_matches(|m| m.set_note("no-such-key", "x").unwrap_or(false)));
        let q = validate::parse_match_page_query(None);
        let page = match_page_payload(&s, &q, false, None);
        assert_eq!(page["records"][0]["hasNote"], json!(true));
        assert!(page["records"][0].get("note").is_none());
        assert_eq!(
            super::match_detail_payload(&s, &key)
                .expect("明细")
                .note
                .as_deref(),
            Some("笔记")
        );
    }

    /// CSV 导出走全量（不脱敏），且带 BOM。
    #[test]
    fn csv_export_includes_every_record() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let csv = s.with_matches(|m| {
            let rows = m.all_records(false);
            hm_data::matches::csv::matches_to_csv(&rows, Default::default())
        });
        assert!(csv.starts_with('\u{feff}'), "TS 侧写 BOM");
        assert!(csv.contains("Alice#1"), "导出不做主播模式脱敏");
        assert_eq!(csv.lines().count(), 3, "表头 + 两条");
    }

    /// IR2-H-11：导出正文锁外拼装——含归档时归档行在前（去重）、筛选与脱敏照旧；
    /// 与旧的「锁内 all_records」口径逐字节一致。
    #[test]
    fn csv_text_with_archive_matches_the_locked_path() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let mut archived = hm_data::matches::record::sanitize_match_record(&record(
            1_600_000_000_000,
            "WON",
            "Old#9",
        ))
        .expect("清洗");
        archived.rank = Some(hm_core::types::RankMedal {
            legend: Some(123),
            ..Default::default()
        });
        hm_data::matches::archive::append_match_archive(
            &hm_data::matches::archive::match_archive_path(&dir.path().join("matches.json")),
            &[archived],
        )
        .expect("归档");
        let locked = s.with_matches(|m| {
            hm_data::matches::csv::matches_to_csv(&m.all_records(true), Default::default())
        });
        let text = super::matches_csv_text(&s, None, true, None);
        assert_eq!(text, locked);
        assert_eq!(text.lines().count(), 4, "表头 + 归档 1 + 活动集 2");
        assert!(text.contains("Old#9"));
        let active_only = super::matches_csv_text(&s, None, false, None);
        assert_eq!(active_only.lines().count(), 3);
        let masked = super::matches_csv_text(&s, None, true, Some("对手"));
        assert!(
            !masked.contains("Alice#1") && !masked.contains("Old#9"),
            "脱敏覆盖归档行"
        );
        let won = hm_data::matches::filter::MatchFilter {
            result: Some("WON".to_string()),
            ..hm_data::matches::filter::MatchFilter::default()
        };
        let filtered = super::matches_csv_text(&s, Some(&won), true, None);
        assert_eq!(
            filtered.lines().count(),
            3,
            "表头 + 两局胜（归档 1 + 活动集 1）"
        );
        let ranked = filter_of(&validate::parse_match_filter(Some(
            &json!({ "rankTier": "legend" }),
        )));
        let filtered = super::matches_csv_text(&s, Some(&ranked), true, None);
        assert_eq!(filtered.lines().count(), 2);
        assert!(filtered.contains("Old#9"));
        assert_eq!(
            super::matches_csv_text(&s, Some(&ranked), false, None)
                .lines()
                .count(),
            1
        );
    }

    /// CSV 不导出出牌，但两局只在出牌上不同仍是不同旧记录；先去重 / 排序 / 筛选，最后脱敏。
    #[test]
    fn csv_legacy_identity_survives_projection_and_masking() {
        use hm_data::matches::{archive::append_match_archive, record::sanitize_match_record};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let mut raw = record(1_600_000_000_000, "WON", "Legacy#9");
        raw.as_object_mut().unwrap().remove("sourceKey");
        raw["myPlayed"] = json!([{ "cardId": "A", "name": "甲", "count": 1 }]);
        raw["note"] = json!("旧备注");
        let first = sanitize_match_record(&raw).expect("旧记录 A");
        raw["myPlayed"][0]["cardId"] = json!("B");
        raw["note"] = json!("保留,\"乙\"");
        let second = sanitize_match_record(&raw).expect("旧记录 B");
        let mut latest = first.clone();
        latest.note = Some("保留 =SUM(A1)".to_string());
        let archive =
            hm_data::matches::archive::match_archive_path(&dir.path().join("matches.json"));
        append_match_archive(&archive, &[first, second, latest]).expect("归档");
        let filter = hm_data::matches::filter::MatchFilter {
            opp_name: Some("Legacy#9".to_string()),
            note: Some("保留".to_string()),
            ..Default::default()
        };
        let mut full = s.with_matches(|m| m.all_records(true));
        full.retain(|r| {
            hm_data::matches::filter::matches_filter(r, Some(&filter), Default::default())
        });
        assert_eq!(full.len(), 2, "出牌不同的两局都要保留，同键只取最后版本");
        hm_domain::streamer::mask_match_opponent_names(&mut full, "对手");
        let expected = hm_data::matches::csv::matches_to_csv(&full, Default::default());
        let actual = super::matches_csv_text(&s, Some(&filter), true, Some("对手"));
        assert_eq!(actual, expected, "排序、转义和脱敏保持逐字节一致");
        assert_eq!(actual.lines().count(), 3);
        assert!(!actual.contains("Legacy#9") && !actual.contains("旧备注"));
        assert!(actual.contains("保留 =SUM(A1)") && actual.contains("保留,\"\"乙\"\""));
        assert_eq!(
            super::matches_csv_text(&s, Some(&filter), false, Some("对手"))
                .lines()
                .count(),
            1,
            "不含归档时只有表头"
        );
    }

    /// 清除战绩：先备份、后清空，journal 不残留，版本号抬起。
    #[test]
    fn clear_matches_backs_up_then_clears() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let before = s.matches_revision();
        let out = s.clear_matches();
        assert!(out.ok, "应当成功：{out:?}");
        assert_eq!(out.cleared, 2);
        assert!(out.backup_path.is_some(), "清除前必须留一份备份");
        assert_eq!(s.with_matches(|m| m.len()), 0);
        assert!(s.matches_revision() > before);
        assert!(
            !dir.path().join("matches.clear-journal.json").exists(),
            "事务日志成功后必须删掉，否则下次启动会回滚"
        );
    }

    /// IR2-I-06：每次清除只留一份用户可见备份（标准包，按 keep=3 修剪）——不再在 userData 根目录
    /// 另写 `matches.pre-clear-<ts>.json(.wal)`（旧实现每次都写、永不修剪）；结果里的「备份」路径
    /// 就是「撤销」要恢复的那个包。
    #[test]
    fn repeated_clears_leave_no_legacy_root_copies() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        for i in 0..5_i64 {
            if i > 0 {
                // 备份包目录名到毫秒：错开一点，免得同名
                std::thread::sleep(std::time::Duration::from_millis(5));
                assert!(
                    s.on_match(&record(1_700_000_120_000 + i, "WON", "Carol#3"), false)
                        .appended
                );
            }
            let out = s.clear_matches();
            assert!(out.ok, "{out:?}");
            assert_eq!(
                out.backup_path, out.undo_backup,
                "界面「备份」与「撤销」必须是同一份"
            );
            assert_eq!(out.backups.as_ref().map(Vec::len), Some(1), "{out:?}");
        }
        let legacy: Vec<String> = std::fs::read_dir(dir.path())
            .expect("readdir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|name| name.starts_with("matches.pre-clear-"))
            .collect();
        assert!(legacy.is_empty(), "根目录不该再有旧式副本：{legacy:?}");
        let packages = hm_data::fs::backup::discover_backup_dirs(dir.path())
            .into_iter()
            .filter(|d| d.to_string_lossy().ends_with("-pre-clear"))
            .count();
        assert_eq!(packages, hm_data::fs::backup::PRE_CLEAR_BACKUP_KEEP);
    }

    /// F2-13：清除前另写一份标准备份包，「从备份恢复」认得出、能一键撤销——
    /// 旧实现只写 userData 根下的改名文件，恢复入口认不出，撤销只能手工改名。
    #[test]
    fn clear_matches_writes_a_restorable_pre_clear_backup_and_undo_restores_it() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let out = s.clear_matches();
        assert!(out.ok, "{out:?}");
        let undo = out.undo_backup.clone().expect("带撤销用的备份包");
        assert_eq!(
            hm_data::fs::backup::latest_pre_clear_backup(dir.path()).as_deref(),
            Some(undo.as_path()),
            "「从备份恢复」认得出"
        );
        assert!(undo.join("manifest.json").is_file());
        assert_eq!(s.with_matches(|m| m.len()), 0);
        s.shutdown();
        // 撤销 = 两段式恢复这个备份包：暂存 → 下次启动换入 → 两局回来
        let staged = restore_staged(&undo, dir.path());
        assert_eq!(staged["ok"], json!(true), "{staged}");
        drop(s);
        hm_data::fs::restore::apply_pending_restore(dir.path()).expect("换入");
        let reopened = test_stores(dir.path());
        assert_eq!(
            reopened.with_matches(|m| m.len()),
            2,
            "撤销后清除前的两局回来"
        );
    }

    /// IR2-I-05（用户裁决）：清除全部战绩时竞技场轮次的胜负固化快照（`ArenaRun.tally`）一并清零——
    /// 轮次行（走增量缓存，指纹含 tally）立刻变 0-0；撤销清除（换回清除前备份包，包里带 arena.json）
    /// 一并恢复原值。r7-data 原先保留快照：清完战绩竞技场页各轮照旧 3-1。
    #[test]
    fn clearing_matches_zeroes_arena_run_tallies_and_undo_restores_them() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let tally = hm_core::types::ArenaRunTally {
            normal_wins: 3,
            normal_losses: 1,
            underground_wins: 0,
            underground_losses: 0,
        };
        s.with_arena(|a| {
            a.begin_run(Some("draft:1"), Some(1_699_990_000_000), false);
            let id = a.current().map(|r| r.id.clone()).expect("轮次");
            assert!(a.set_run_tally(&id, tally.clone()));
        });
        s.bump_arena_revision();
        let wl = |s: &std::sync::Arc<Stores>| {
            let view = s.arena_runs_view(false);
            assert_eq!(view.rows.len(), 1);
            (view.rows[0].wins, view.rows[0].losses)
        };
        // 首次构建把行放进增量缓存；天梯两局不归这一轮，胜负全来自固化快照
        assert_eq!(wl(&s), (3, 1), "前提：固化快照 3-1");
        let out = s.clear_matches();
        assert!(out.ok, "{out:?}");
        assert!(
            s.with_arena(|a| a.list().iter().all(|r| r.tally.is_none())),
            "清除战绩时轮次胜负快照一并清零"
        );
        assert_eq!(wl(&s), (0, 0), "轮次行（缓存重建）随之 0-0");
        let undo = out.undo_backup.clone().expect("带撤销用的备份包");
        assert!(
            undo.join("arena.json").is_file(),
            "清除前备份包带着竞技场轮次档"
        );
        s.shutdown();
        let staged = restore_staged(&undo, dir.path());
        assert_eq!(staged["ok"], json!(true), "{staged}");
        drop(s);
        hm_data::fs::restore::apply_pending_restore(dir.path()).expect("换入");
        let reopened = test_stores(dir.path());
        assert_eq!(reopened.with_matches(|m| m.len()), 2, "战绩回来");
        assert_eq!(
            reopened.with_arena(|a| a.list().first().and_then(|r| r.tally.clone())),
            Some(tally),
            "撤销清除时轮次胜负快照一并恢复"
        );
        assert_eq!(wl(&reopened), (3, 1));
    }

    #[test]
    fn png_size_reads_ihdr_and_rejects_garbage() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&800u32.to_be_bytes());
        png.extend_from_slice(&600u32.to_be_bytes());
        png.extend_from_slice(&[0u8; 9]);
        assert_eq!(png_size(&png), Some((800.0, 600.0)));
        assert_eq!(png_size(b"not a png at all, really not one here"), None);
    }

    #[test]
    fn base64_roundtrip_and_reject() {
        assert_eq!(decode_base64("aGVsbG8=").as_deref(), Some(&b"hello"[..]));
        assert!(decode_base64("!!!!").is_none());
    }

    #[test]
    fn share_png_data_url_reaches_save_with_exact_image_bytes() {
        use base64::Engine as _;
        let expected = include_bytes!("../../icons/32x32.png");
        let data_url = json!(format!(
            "data:image/png;base64,{}",
            base64::engine::general_purpose::STANDARD.encode(expected)
        ));
        let validated = validate::parse_share_image_data_url(Some(&data_url)).expect("PNG URL");
        let decoded = decode_share_png(&validated).expect("合法分享图必须能进入保存窗口");
        assert_eq!(decoded, expected);
        let image = tauri::image::Image::from_bytes(&decoded).expect("剪贴板可解码");
        assert_eq!((image.width(), image.height()), (32, 32));
    }

    #[test]
    fn share_png_rejects_invalid_payload_and_oversized_dimensions_before_save() {
        use base64::Engine as _;
        for invalid in [
            "",
            "data:image/jpeg;base64,AAAA",
            "data:image/png;base64,!!!!",
            "data:image/png;base64,aGVsbG8=",
        ] {
            assert!(decode_share_png(invalid).is_none(), "{invalid}");
        }
        let mut png = include_bytes!("../../icons/32x32.png").to_vec();
        for (width, height) in [(0u32, 32u32), (9000, 32), (8000, 8000)] {
            png[16..20].copy_from_slice(&width.to_be_bytes());
            png[20..24].copy_from_slice(&height.to_be_bytes());
            let data_url = format!(
                "data:image/png;base64,{}",
                base64::engine::general_purpose::STANDARD.encode(&png)
            );
            assert!(decode_share_png(&data_url).is_none(), "{width}×{height}");
        }
    }

    /// 备份：白名单文件进包 + manifest 带逐文件摘要，且是原子发布（暂存目录不留）。
    #[test]
    fn backup_writes_manifest_and_publishes_atomically() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        s.shutdown();
        let out_dir = tempfile::tempdir().expect("目标目录");
        let out = run_backup(out_dir.path(), dir.path(), "9.9.9");
        assert_eq!(out["ok"], json!(true), "备份应当成功：{out}");
        let copied: Vec<&str> = out["copied"]
            .as_array()
            .expect("copied")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        // 两条战绩还没触发快照压缩，盘上只有 WAL——备份必须把它带上，
        // 否则「备份后恢复」会丢掉尚未进快照的那几局。
        assert!(
            copied.contains(&"matches.json.wal") || copied.contains(&"matches.json"),
            "战绩文件必须进备份包：{copied:?}"
        );
        // 只搬白名单：目录里别的文件（如 cards/ 缓存）一律不进包
        for name in &copied {
            assert!(
                hm_data::fs::backup::BACKUP_USER_DATA_FILES.contains(name)
                    || name.starts_with("skins/")
                    || name.starts_with("replays/"),
                "{name} 不在备份白名单里"
            );
        }
        let dest = std::path::PathBuf::from(out["path"].as_str().expect("path"));
        let manifest: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dest.join("manifest.json")).expect("manifest"),
        )
        .expect("manifest json");
        assert_eq!(manifest["format"], json!(2));
        assert_eq!(manifest["version"], json!("9.9.9"));
        assert!(manifest["entries"]
            .as_array()
            .is_some_and(|e| !e.is_empty()));
        // 暂存目录不得残留
        let leftovers: Vec<String> = std::fs::read_dir(out_dir.path())
            .expect("readdir")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with(".hearthmate-backup-"))
            .collect();
        assert!(
            leftovers.is_empty(),
            "暂存目录应当已 rename 走：{leftovers:?}"
        );
    }

    /// 完整战绩文件组复制后再写入 50 局触发 compact，备份仍精确对应捕获时的 150 局。
    /// 这里的宿主回调已在整个文件组之后；归档锁外复制中的交错由 MatchService 回归覆盖。
    #[test]
    fn backup_group_excludes_writes_after_its_capture() {
        use hm_data::matches::store::{MatchStore, MatchStoreOptions};
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        for i in 0..150 {
            assert!(
                s.on_match(&record(1_700_000_000_000 + i * 60_000, "WON", "A"), false)
                    .appended
            );
        }
        let staging = tempfile::tempdir().expect("暂存");
        let mut wrote = false;
        let copied = s
            .backup_copy_into(staging.path(), &mut |name| {
                if name != "matches.json" || wrote {
                    return;
                }
                wrote = true;
                for i in 150..200 {
                    assert!(
                        s.on_match(&record(1_700_000_000_000 + i * 60_000, "WON", "A"), false)
                            .appended
                    );
                }
            })
            .expect("复制");
        assert!(wrote, "已在文件组复制后落库");
        assert!(copied.contains(&"matches.json".to_string()), "{copied:?}");
        let restored = MatchStore::open(
            &staging.path().join("matches.json"),
            MatchStoreOptions::default(),
        );
        assert_eq!(
            restored.list().iter().map(|r| r.ts).collect::<Vec<_>>(),
            (0..150)
                .map(|i| 1_700_000_000_000 + i * 60_000)
                .collect::<Vec<_>>(),
            "备份必须精确包含捕获时的 150 局"
        );
        assert_eq!(s.with_matches(|m| m.len()), 200, "备份之后那 50 局照常落库");
    }

    /// B4-10：备份前冲刷口径——重试队列 spill 写不出时必须回 `write`（TS 同），
    /// 否则正在重试的战绩不进备份包，界面却显示成功。
    #[test]
    fn backup_fails_when_pending_spill_cannot_be_written() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        // pending-matches.json 被一个同名目录占住：spill 必失败
        std::fs::create_dir(dir.path().join("pending-matches.json")).expect("占位目录");
        let out_dir = tempfile::tempdir().expect("目标目录");
        let out = super::backup_stores_into(&s, out_dir.path(), "9.9.9");
        assert_eq!(out["ok"], json!(false), "{out}");
        assert_eq!(out["error"], json!("write"));
        let published: Vec<_> = std::fs::read_dir(out_dir.path())
            .expect("readdir")
            .flatten()
            .collect();
        assert!(published.is_empty(), "失败不得留下备份包 / 暂存目录");
    }

    /// B4-03：新复制路径与旧的整表复制产物一致（白名单顺序、目录树、manifest）。
    #[test]
    fn backup_stores_into_publishes_whitelisted_files_in_order() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        std::fs::write(dir.path().join("settings.json"), "{}").expect("写设置");
        std::fs::write(dir.path().join("decks.json"), "[]").expect("写卡组库");
        let out_dir = tempfile::tempdir().expect("目标目录");
        let out = super::backup_stores_into(&s, out_dir.path(), "9.9.9");
        assert_eq!(out["ok"], json!(true), "{out}");
        let copied: Vec<&str> = out["copied"]
            .as_array()
            .expect("copied")
            .iter()
            .filter_map(serde_json::Value::as_str)
            .collect();
        let order: Vec<usize> = copied
            .iter()
            .map(|n| {
                hm_data::fs::backup::BACKUP_USER_DATA_FILES
                    .iter()
                    .position(|w| w == n)
                    .expect("白名单内")
            })
            .collect();
        let mut sorted = order.clone();
        sorted.sort_unstable();
        assert_eq!(order, sorted, "manifest 按白名单顺序：{copied:?}");
        assert!(copied.contains(&"settings.json") && copied.contains(&"decks.json"));
    }

    /// 恢复：只搬白名单；没有清单的目录是 `invalid`，空 userData 的备份回 `empty`。IR2-B-02（C2-12 ③）：原先打的是只在测试里用的
    /// `backup::restore_user_data_files` 副本（拿掉生产 `stage_restore` 的白名单它照样绿）；
    /// 改打生产入口 `restore_backup_blocking`（→ `stage_restore`）→ `apply_pending_restore`。
    #[test]
    fn restore_copies_whitelisted_files_only() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        s.shutdown();
        let backup = tempfile::tempdir().expect("备份目录");
        let out = run_backup(backup.path(), dir.path(), "9.9.9");
        let src = std::path::PathBuf::from(out["path"].as_str().expect("path"));
        std::fs::write(src.join("not-in-whitelist.json"), "{}").expect("写干扰文件");
        let target = tempfile::tempdir().expect("恢复目标");
        let staged = restore_staged(&src, target.path());
        assert_eq!(staged["ok"], json!(true), "{staged}");
        let restored: Vec<String> =
            serde_json::from_value(staged["restored"].clone()).expect("restored 是文件名列表");
        assert!(
            restored
                .iter()
                .any(|n| n == "matches.json.wal" || n == "matches.json"),
            "战绩文件必须被搬回：{restored:?}"
        );
        assert!(
            !restored.iter().any(|n| n == "not-in-whitelist.json"),
            "白名单外的文件不暂存：{restored:?}"
        );
        assert!(matches!(
            hm_data::fs::restore::apply_pending_restore(target.path()).expect("换入"),
            hm_data::fs::restore::RestoreOutcome::Applied { .. }
        ));
        assert!(!target.path().join("not-in-whitelist.json").exists());
        let empty = tempfile::tempdir().expect("空目录");
        let none = restore_staged(empty.path(), target.path());
        assert_eq!(
            none,
            json!({ "ok": false, "error": "invalid", "reason": { "key": "restore.defect.manifest" } }),
            "没有清单的目录 → error:'invalid'"
        );
        let blank = tempfile::tempdir().expect("空 userData");
        let blank_out = tempfile::tempdir().expect("空备份");
        let published = run_backup(blank_out.path(), blank.path(), "9.9.9");
        let blank_pkg = std::path::PathBuf::from(published["path"].as_str().expect("path"));
        assert_eq!(
            restore_staged(&blank_pkg, target.path()),
            json!({ "ok": false, "error": "empty" }),
            "空 userData 的备份 → error:'empty'"
        );
    }

    /// IR2-D-04：战棋记录的 `bgLastCombat`（最后一战双方阵容）不随分页下发（IR-G1c-11），它唯一的出口是
    /// 单局「导出回放」——按键取整条记录（`find_match_record`，活动集 / 归档都取完整行），导出件的
    /// `record.bgLastCombat` 就是外部模拟器要粘的盘面。锁住「分页不带、整条记录带」：谁把整条记录也
    /// 轻量化，这个每局都写的字段就彻底无人可读了。
    #[test]
    fn bg_last_combat_reaches_the_replay_export_but_not_the_page() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        let mut rec = record(1_700_000_000_000, "WON", "Carol#3");
        rec["gameType"] = json!("GT_BATTLEGROUNDS");
        rec["bgPlace"] = json!(1);
        rec["bgLastCombat"] = json!({
            "mine": [{ "cardId": "BG_TEST_1", "atk": 3, "health": 4 }],
            "opp": [{ "cardId": "BG_TEST_2", "atk": 2, "health": 2 }],
            "myHero": "TB_BaconShop_HERO_01",
        });
        assert!(s.on_match(&rec, false).appended);
        let q = validate::parse_match_page_query(None);
        let page = match_page_payload(&s, &q, false, None);
        let row = &page["records"][0];
        assert!(row.get("bgLastCombat").is_none(), "分页不下发盘面：{row}");
        let key = row["recordKey"].as_str().expect("recordKey").to_string();
        let full = find_match_record(&s, &key).expect("按键取整条记录");
        let board = full
            .bg_last_combat
            .expect("导出回放取的整条记录带最后一战阵容");
        assert_eq!((board.mine.len(), board.opp.len()), (1, 1));
        assert_eq!(board.my_hero.as_deref(), Some("TB_BaconShop_HERO_01"));
    }

    /// CR-44：恢复只暂存 + 写标记，**不动** userData——内存里的旧 store 在重启前的任何回写
    /// （退出 flush / 设置变更 / 下一局落库）都写不到恢复结果上；下次启动 store 打开前才换入。
    #[test]
    fn restore_stages_and_swaps_in_before_stores_open() {
        let root = tempfile::tempdir().expect("临时目录");
        let ud = root.path().join("userData");
        let src = root.path().join("src");
        std::fs::create_dir_all(&ud).expect("mkdir");
        std::fs::create_dir_all(&src).expect("mkdir");
        std::fs::write(src.join("arena.json"), "{\"runs\":[],\"restored\":true}")
            .expect("写备份源");
        let published = run_backup(&root.path().join("backup"), &src, "9.9.9");
        let bk = std::path::PathBuf::from(published["path"].as_str().expect("path"));
        std::fs::write(ud.join("arena.json"), "{\"current\":true}").expect("写当前");
        let out = restore_staged(&bk, &ud);
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(out["restored"], json!(["arena.json"]));
        assert_eq!(
            std::fs::read_to_string(ud.join("arena.json")).expect("读"),
            "{\"current\":true}",
            "重启前 userData 不得被改写"
        );
        assert_eq!(out["restarting"], json!(true), "成功后要自动重启");
        // 下次启动：Stores::open 之前换入
        assert!(matches!(
            hm_data::fs::restore::apply_pending_restore(&ud).expect("换入"),
            hm_data::fs::restore::RestoreOutcome::Applied { .. }
        ));
        assert_eq!(
            std::fs::read_to_string(ud.join("arena.json")).expect("读"),
            "{\"runs\":[],\"restored\":true}"
        );
        // 没有清单的目录：不暂存、不重启
        let empty = root.path().join("empty");
        std::fs::create_dir_all(&empty).expect("mkdir");
        let out = restore_staged(&empty, &ud);
        assert_eq!(
            out,
            json!({ "ok": false, "error": "invalid", "reason": { "key": "restore.defect.manifest" } })
        );
    }

    /// round-14 §14.3 第 7 条（用户裁定 2026-11-07）：确认恢复后的重启排期——toast 时长内不发起（回复先回渲染层），
    /// 到点经注入的重启入口发起**一次**，原因串 `restore-data`（`[shutdown] 发起整应用重启（restore-data）`）。
    /// 生产接的是 `restart_guard::request_restart`（先起看门狗）：MockRuntime 的 `request_exit` 未实现、看门狗
    /// 也不能在测试进程里起（到点会拉起新进程并结束本进程），所以这里只能接记录型替身；那一行胶水见
    /// `restore_data` 末尾的注释。
    #[test]
    fn restore_confirm_schedules_one_restart_with_the_restore_reason_after_the_toast_delay() {
        use std::sync::mpsc::{self, RecvTimeoutError};
        use std::time::{Duration, Instant};
        let (tx, rx) = mpsc::channel();
        let delay = Duration::from_millis(300);
        let started = Instant::now();
        super::schedule_restore_restart(delay, move |reason| {
            tx.send((reason.to_string(), started.elapsed()))
                .expect("用例还在等");
        });
        assert_eq!(
            rx.recv_timeout(Duration::from_millis(100)),
            Err(RecvTimeoutError::Timeout),
            "toast 时长内不得发起重启（回复要先回到渲染层）"
        );
        let (reason, at) = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("到点要发起重启");
        assert_eq!(reason, "restore-data", "原因串是看门狗日志里认的那一个");
        assert!(at >= delay, "提前发起：{at:?} < {delay:?}");
        // 替身随任务结束被丢弃（Disconnected）；万一丢弃得晚就是 Timeout——两者都是「没有第二次」
        assert!(
            rx.recv_timeout(Duration::from_millis(200)).is_err(),
            "只发起一次"
        );
    }

    /// IR2-G-10：旧调用也只进入预览，确认消费已选中的 pre-clear 副本，不重新取最新包。
    #[test]
    fn undo_clear_restore_waits_for_confirmation_of_the_selected_package() {
        use super::{begin_restore, RestoreDataAction, RestoreState};
        let opts = validate::parse_restore_opts(Some(&json!({"preClear": true}))).expect("旧调用");
        assert_eq!(opts.action, RestoreDataAction::Preview);
        assert!(opts.pre_clear);
        assert_eq!(
            validate::parse_restore_opts(None).expect("缺省").action,
            RestoreDataAction::Preview
        );
        assert!(validate::parse_restore_opts(Some(&json!({"action":"unknown"}))).is_none());
        let mut state = RestoreState::Idle;
        assert_eq!(
            begin_restore(&mut state, RestoreDataAction::Confirm).expect_err("尚未选择"),
            IpcErrorCode::NotPrepared
        );
        assert!(begin_restore(&mut state, opts.action)
            .expect("开始预览")
            .is_none());
        assert_eq!(
            begin_restore(&mut state, opts.action).expect_err("预览单飞"),
            IpcErrorCode::Busy
        );
        let root = tempfile::tempdir().expect("目录");
        let ud = root.path();
        let publish = |stamp: &str, ms: i64, selected: i64| {
            use hm_data::fs::backup::*;
            std::fs::write(
                ud.join("arena.json"),
                format!(r#"{{"runs":[],"selected":{selected}}}"#),
            )
            .expect("当前轮次");
            publish_backup(
                &backups_dir(ud),
                ud,
                "0.9.0",
                stamp,
                ms,
                PRE_CLEAR_BACKUP_SUFFIX,
                &[],
                |staging| backup_copy_user_data_files(&["arena.json"], ud, staging),
            )
            .expect("发布清除前备份")
            .0
        };
        let first = publish("2026-10-01T00:00:00.000Z", 1, 1);
        let selected = hm_data::fs::backup::latest_pre_clear_backup(ud).expect("最新清除包");
        let prepared = super::prepare_restore_blocking(&selected, ud).expect("校验");
        assert!(!ud.join(hm_data::fs::restore::RESTORE_MARKER_FILE).exists());
        state = RestoreState::Ready(Box::new(prepared));
        let resumed = begin_restore(&mut state, RestoreDataAction::Preview)
            .expect("重载后续接")
            .expect("原副本");
        assert_eq!(
            resumed.preview().source_name,
            first.file_name().expect("包名").to_string_lossy()
        );
        assert!(
            !ud.join(hm_data::fs::restore::RESTORE_MARKER_FILE).exists(),
            "续接仍不排期"
        );
        state = RestoreState::Ready(resumed);
        let newer = publish("2026-10-02T00:00:00.000Z", 2, 2);
        assert_eq!(
            hm_data::fs::backup::latest_pre_clear_backup(ud),
            Some(newer)
        );
        let prepared = begin_restore(&mut state, RestoreDataAction::Confirm)
            .expect("确认")
            .expect("有副本");
        assert_eq!(
            begin_restore(&mut state, RestoreDataAction::Confirm).expect_err("不能重复排期"),
            IpcErrorCode::Busy
        );
        assert!(super::confirm_restore_blocking(*prepared).ok);
        hm_data::fs::restore::apply_pending_restore(ud).expect("重启换入");
        assert_eq!(
            std::fs::read_to_string(ud.join("arena.json")).expect("读取"),
            r#"{"runs":[],"selected":1}"#
        );
    }

    /* ─────────── WASM 批 0 ①（w0-typed-a）：回包类型化后的线上形状对拍 ─────────── */

    /// `get-match-page` / `get-match-summary` / `get-archive-summary`：回包 `IpcReply<契约类型>` 的 `Data` 与契约类型
    /// 本体同字节（原命令就是 `to_value(契约类型)`），读回再写出不变。
    #[test]
    fn match_readers_reply_with_the_contract_types_unchanged() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let page =
            super::match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
        let text = wire_text(&page);
        let reply = IpcReply::Data(page);
        assert_eq!(wire_text(&reply), text);
        let back: IpcReply<MatchPageReply> = serde_json::from_str(&text).expect("读回");
        assert_eq!(back, reply);
        assert_eq!(
            keys(&wire(&reply)),
            [
                "total",
                "records",
                "revision",
                "reset",
                "removedKeys",
                "archived"
            ]
        );

        let summary = s.with_matches(|m| m.summary(None, false));
        let legacy = wire_text(&wire(&summary));
        let reply = IpcReply::Data(summary);
        assert_eq!(wire_text(&reply), legacy, "与原 to_value(summary) 同字节");
        let back: IpcReply<hm_core::types::MatchSummary> =
            serde_json::from_str(&legacy).expect("读回");
        assert_eq!(back, reply);

        let archive = super::archive_summary_payload(&s);
        let text = wire_text(&archive);
        let reply = IpcReply::Data(archive);
        assert_eq!(wire_text(&reply), text);
        let back: IpcReply<ArchiveSummaryReply> = serde_json::from_str(&text).expect("读回");
        assert_eq!(back, reply);
        let failed: IpcReply<ArchiveSummaryReply> =
            serde_json::from_str(r#"{"ok":false,"error":"forbidden"}"#).expect("读回");
        assert_eq!(
            failed,
            IpcReply::failed(IpcErrorCode::Forbidden),
            "越权信封不会被读成数据"
        );
    }

    /// WASM 批 2（M-06「摘要为唯一口径」）：`get-match-summary` 回包附段位折线 / MMR 曲线 / 月度趋势 / 筛选选项
    /// （与分享图数字一样恒给），只有战棋局时附战棋四格；存储层的摘要本体（金标口径）照旧不带。
    /// `get-match-detail` 附单局留牌对比（只在有调度记录的那局）。
    #[test]
    fn match_summary_reply_and_page_rows_carry_the_host_views() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = test_stores(dir.path());
        let mut low = record(1_700_000_000_000, "WON", "Alice#1");
        low["rank"] = json!({ "league": 5, "stars": 26, "starScale": 50 });
        let mut high = record(1_700_000_060_000, "LOST", "Bob#2");
        high["rank"] = json!({ "league": 5, "stars": 46, "starScale": 50 });
        high["mulligan"] = json!({
            "initial": [
                { "cardId": "A", "name": "甲", "advice": "keep" },
                { "cardId": "B", "name": "乙" },
            ],
            "replaced": [{ "cardId": "B", "name": "乙" }],
            "final": [{ "cardId": "A", "name": "甲" }, { "cardId": "C", "name": "丙" }],
            "coin": false,
        });
        let mut bg = record(1_700_000_120_000, "WON", "Carol#3");
        bg["gameType"] = json!("GT_BATTLEGROUNDS");
        bg["bgPlace"] = json!(3);
        bg["bgRating"] = json!(6000);
        bg["bgHeroCardId"] = json!("TB_BaconShop_HERO_01_SKIN_A");
        for rec in [&low, &high, &bg] {
            assert!(s.on_match(rec, false).appended, "{rec}");
        }

        let reply = super::match_summary_payload(&s, None);
        let rank = reply.rank_series.as_ref().expect("段位折线恒给");
        let scores: Vec<i64> = rank.points.iter().map(|p| p.score).collect();
        assert_eq!(scores, [26, 46], "StarLevel 口径（IR2-C-01）：升段折线上升");
        assert_eq!(
            rank.last.as_ref().map(|l| (l.tier, l.n)),
            Some((Some(hm_core::types::RankTier::Diamond), Some(5))),
            "末点「钻石 5」"
        );
        let mmr = reply.bg_rating_series.as_ref().expect("MMR 曲线恒给");
        assert_eq!(mmr.solo.points.len(), 1);
        assert!(mmr.duo.points.is_empty());
        assert_eq!(reply.month_trend.as_ref().map(|t| t.bars.len()), Some(1));
        assert!(reply.share_card.is_some());
        assert!(reply.bg_only_metrics.is_none(), "有构筑局：不换战棋四格");
        // r10 补缺：四宫格行 / 战棋统计卡 / 留牌百分比随回包附上
        assert_eq!(
            reply
                .bar_rows
                .as_ref()
                .map(|r| r.by_class.iter().map(|b| b.total).sum::<i64>()),
            Some(2),
            "四宫格只算非战棋局"
        );
        assert_eq!(
            reply
                .bg_stats
                .as_ref()
                .and_then(|b| b.solo.as_ref())
                .map(|s| (s.games, s.avg)),
            Some((1, Some(3.0))),
            "战棋统计卡：单人 1 局、场均第 3 名"
        );
        assert_eq!(
            reply
                .mulligan
                .as_ref()
                .and_then(|m| m.groups.first())
                .map(|g| (g.win_rate, g.advice_rate)),
            Some((Some(0), Some(100))),
            "留牌统计：那一局输了、建议留且留下"
        );

        // 选中一个全集里没有的职业：筛选选项照样留着它（R-05），筛完没有天梯局
        let picked = super::match_summary_payload(&s, Some(&json!({ "myClass": "PRIEST" })));
        assert_eq!(
            picked.filter_options.as_ref().map(|f| f.my_classes.clone()),
            Some(vec!["MAGE".to_string(), "PRIEST".to_string()])
        );
        assert!(picked
            .rank_series
            .as_ref()
            .is_some_and(|r| r.points.is_empty()));

        // 只看战棋：顶部换战棋四格（局数 1、最佳第 3 名）
        let bg_only =
            super::match_summary_payload(&s, Some(&json!({ "gameType": "GT_BATTLEGROUNDS" })));
        assert_eq!(
            bg_only
                .bg_only_metrics
                .as_ref()
                .map(|m| (m.duo, m.games, m.best)),
            Some((false, 1, Some(3)))
        );

        // 摘要本体（存储层缓存 / fixtures/golden/matches）不带任何派生字段
        let body = s.with_matches(|m| m.summary(None, false));
        assert!(body.share_card.is_none() && body.rank_series.is_none());
        assert!(body.bg_rating_series.is_none() && body.month_trend.is_none());
        assert!(body.filter_options.is_none() && body.bg_only_metrics.is_none());
        assert!(body.bar_rows.is_none() && body.bg_stats.is_none());
        assert_eq!(
            body.mulligan
                .as_ref()
                .and_then(|m| m.groups.first())
                .map(|g| g.win_rate),
            Some(None),
            "留牌统计本体只带计数"
        );

        let page =
            super::match_page_payload(&s, &validate::parse_match_page_query(None), false, None);
        let details: Vec<_> = page
            .records
            .iter()
            .map(|r| super::match_detail_payload(&s, &r.record_key).expect("按需明细"))
            .collect();
        let has_view: Vec<bool> = details.iter().map(|r| r.mulligan_view.is_some()).collect();
        assert_eq!(has_view, [false, true, false], "只有带调度记录的那局");
        let view = details[1].mulligan_view.as_ref().expect("留牌对比");
        let drawn: Vec<&str> = view.drawn.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(drawn, ["C"]);
        assert_eq!((view.advice_agree, view.advice_n), (1, 1));
        assert!(
            wire(&page.records[0]).get("mulliganView").is_none(),
            "没有调度记录的行不写这个键"
        );
        // r10 补缺：战棋行带基础英雄 id（去 `_SKIN_*`），构筑行不写这个键
        let hero_ids: Vec<Option<&str>> = page
            .records
            .iter()
            .map(|r| r.bg_hero_base_id.as_deref())
            .collect();
        assert_eq!(
            hero_ids.iter().flatten().collect::<Vec<_>>(),
            [&"TB_BaconShop_HERO_01"],
            "{hero_ids:?}"
        );
        assert!(page
            .records
            .iter()
            .filter(|r| r.game_type.as_deref() != Some("GT_BATTLEGROUNDS"))
            .all(|r| wire(r).get("bgHeroBaseId").is_none()));
    }

    /// `set-match-note` 的裸 `bool`、`set-arena-mode` 的裸三态串（`ok` / `unchanged` / `notFound`）。
    #[test]
    fn bare_value_replies_keep_their_wire_form() {
        use hm_data::arena::store::SetRunModeResult as R;
        assert_eq!(wire_text(&IpcReply::Data(true)), "true");
        assert_eq!(wire_text(&IpcReply::Data(false)), "false");
        for (result, text) in [
            (R::Ok, r#""ok""#),
            (R::Unchanged, r#""unchanged""#),
            (R::NotFound, r#""notFound""#),
        ] {
            let reply = IpcReply::Data(super::arena_mode_reply(result));
            assert_eq!(wire_text(&reply), text);
            let back: IpcReply<ArenaModeSetResult> = serde_json::from_str(text).expect("读回");
            assert_eq!(back, reply);
        }
    }

    /// `import-opp-from-match` 的前半：失败信封是 `{"ok":false,"error":"notFound"}`。
    #[test]
    fn opp_deck_from_match_failures_are_not_found_envelopes() {
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        let key = s.with_matches(|m| hm_data::matches::record::match_record_key(&m.list()[0]));
        for k in ["", "no-such-key", key.as_str()] {
            let err = super::opp_deck_code_from_match(&s, k).expect_err("拼不出卡组码");
            assert_eq!(
                wire_text(&err),
                r#"{"ok":false,"error":"notFound"}"#,
                "{k:?}：没有对手打出记录也是 notFound"
            );
        }
    }

    #[test]
    fn opponent_deck_import_preserves_the_record_format() {
        let dir = tempfile::tempdir().expect("临时目录");
        let stores = test_stores(dir.path());
        crate::stores::test_load_cards(
            &stores,
            &json!([
                {"id": "HERO_06", "dbfId": 274, "name": "Malfurion", "cost": 0, "type": "HERO", "cardClass": "DRUID"},
                {"id": "CS2_029", "dbfId": 315, "name": "Fireball", "cost": 4, "type": "SPELL", "cardClass": "MAGE"}
            ]),
        );
        for (index, (format, expected)) in [
            ("FT_STANDARD", 2),
            ("FT_WILD", 1),
            ("FT_CLASSIC", 3),
            ("FT_TWIST", 4),
        ]
        .into_iter()
        .enumerate()
        {
            let mut row = record(1_700_000_000_000 + index as i64, "WON", "opponent");
            row["formatType"] = json!(format);
            row["oppPlayed"] = json!([{"cardId": "CS2_029", "name": "Fireball", "count": 2}]);
            assert!(stores.on_match(&row, false).appended);
            let key = format!(
                "source:{}",
                row["sourceKey"].as_str().expect("测试记录来源键")
            );
            let code = super::opp_deck_code_from_match(&stores, &key).expect("对手卡组");
            let decoded = hm_core::deckstring::decode_deckstring(&code).expect("解码");
            assert_eq!(decoded.format, expected, "{format}");
        }
    }

    /// 三条存盘命令的 `IpcSavedPath`：成功只带 `path`、不写 `error`；取消 / 写盘 / 坏数据 / 找不到 / 越权等
    /// 失败只带各自的 `error` 码、不写 `path`；读回不变。
    #[test]
    fn saved_path_replies_keep_the_legacy_bytes() {
        let cases = [
            (
                IpcSavedPath::saved("/tmp/a.csv"),
                r#"{"ok":true,"path":"/tmp/a.csv"}"#,
            ),
            (
                IpcSavedPath::failure(IpcErrorCode::Cancel),
                r#"{"ok":false,"error":"cancel"}"#,
            ),
            (
                IpcSavedPath::failure(IpcErrorCode::Write),
                r#"{"ok":false,"error":"write"}"#,
            ),
            (
                IpcSavedPath::failure(IpcErrorCode::BadData),
                r#"{"ok":false,"error":"badData"}"#,
            ),
            (
                IpcSavedPath::failure(IpcErrorCode::NotFound),
                r#"{"ok":false,"error":"notFound"}"#,
            ),
            (
                IpcSavedPath::failure(IpcErrorCode::Error),
                r#"{"ok":false,"error":"error"}"#,
            ),
            (
                IpcSavedPath::from(hm_contract::ipc::IpcResult::failure(
                    IpcErrorCode::Forbidden,
                )),
                r#"{"ok":false,"error":"forbidden"}"#,
            ),
        ];
        for (typed, legacy) in cases {
            assert_eq!(wire_text(&typed), legacy);
            let back: IpcSavedPath = serde_json::from_str(legacy).expect("读回");
            assert_eq!(back, typed);
        }
    }

    /// `backup-data`：成功 `{ ok, copied, path }`、失败 `{ ok: false, copied: [], error: "write" }`，键序与原 `json!` 同。
    #[test]
    fn backup_reply_matches_the_hand_built_json() {
        assert_eq!(
            wire_text(&BackupDataReply::failed(IpcErrorCode::Write)),
            wire_text(&json!({ "ok": false, "copied": [], "error": "write" }))
        );
        let dir = tempfile::tempdir().expect("临时目录");
        let s = seeded(dir.path());
        s.shutdown();
        let out_dir = tempfile::tempdir().expect("目标目录");
        let out = run_backup(out_dir.path(), dir.path(), "9.9.9");
        assert_eq!(keys(&out), ["ok", "copied", "path"], "{out}");
        let reply: IpcReply<BackupDataReply> = serde_json::from_value(out.clone()).expect("读回");
        assert!(matches!(reply, IpcReply::Data(ref r) if r.ok), "{out}");
        assert_eq!(wire(&reply), out);
    }

    /// `restore-data`：成功 `{ ok: true, restored, restarting: true }`、失败 `{ ok: false, error }`，键序与原 `json!` 同。
    #[test]
    fn restore_reply_matches_the_hand_built_json() {
        let root = tempfile::tempdir().expect("临时目录");
        let ud = root.path().join("userData");
        let src = root.path().join("src");
        std::fs::create_dir_all(&ud).expect("mkdir");
        std::fs::create_dir_all(&src).expect("mkdir");
        std::fs::write(src.join("arena.json"), "{\"runs\":[]}").expect("写备份源");
        let published = run_backup(&root.path().join("backup"), &src, "9.9.9");
        let bk = std::path::PathBuf::from(published["path"].as_str().expect("path"));
        let prepared = super::prepare_restore_blocking(&bk, &ud).expect("预览");
        let preview = RestoreDataReply::prepared(prepared.preview().clone());
        let value = wire(&preview);
        assert_eq!(
            value["preview"]["sourceName"],
            json!(bk.file_name().expect("包名").to_string_lossy())
        );
        assert_eq!(value["preview"]["entries"][0]["kind"], json!("file"));
        assert!(value.get("restarting").is_none());
        assert_eq!(
            serde_json::from_value::<RestoreDataReply>(value).expect("预览读回"),
            preview
        );
        let staged = super::confirm_restore_blocking(prepared);
        assert_eq!(
            wire_text(&staged),
            r#"{"ok":true,"restored":["arena.json"],"restarting":true}"#
        );
        let back: RestoreDataReply = serde_json::from_value(wire(&staged)).expect("读回");
        assert_eq!(back, staged);
        let blank = root.path().join("blank");
        std::fs::create_dir_all(&blank).expect("mkdir");
        let blank_out = run_backup(&root.path().join("blank-backup"), &blank, "9.9.9");
        let blank_pkg = std::path::PathBuf::from(blank_out["path"].as_str().expect("path"));
        assert_eq!(
            wire_text(&restore_backup_blocking(&blank_pkg, &ud)),
            r#"{"ok":false,"error":"empty"}"#
        );
        // 取消 / 越权：`{ ok: false, error: "cancel" | "forbidden" }` 的字节
        assert_eq!(
            wire_text(&RestoreDataReply::from(
                hm_contract::ipc::IpcResult::failure(IpcErrorCode::Cancel)
            )),
            r#"{"ok":false,"error":"cancel"}"#
        );
    }

    /// r13 b2-09：暂存失败（`write`）带上按 IO 错误类别写的短因（`status_page::err_text`），
    /// 其余失败（`empty` / `cancel` / `forbidden`）照旧不带——线上字节不变。
    #[test]
    fn restore_write_failure_carries_the_short_reason() {
        use hm_data::fs::FsError;
        let io = |kind: std::io::ErrorKind, path: &str| FsError::Io {
            op: "rename",
            path: std::path::PathBuf::from(path),
            source: std::io::Error::from(kind),
        };
        assert_eq!(
            wire(&super::restore_write_failed(&io(
                std::io::ErrorKind::PermissionDenied,
                "/ud/.restore-staging/matches.json"
            ))),
            json!({ "ok": false, "error": "write", "reason": { "key": "err.kind.perm" } })
        );
        assert_eq!(
            wire(&super::restore_write_failed(&io(
                std::io::ErrorKind::TimedOut,
                "/ud/backup/arena.json"
            )))["reason"],
            json!({ "key": "err.kind.timeout" })
        );
        // 认不出种类、但带 Windows 路径（像系统错误串）→ 通用「发生错误」，路径不上屏
        assert_eq!(
            wire(&super::restore_write_failed(&io(
                std::io::ErrorKind::Other,
                "C:\\Users\\x\\AppData\\matches.json"
            )))["reason"],
            json!({ "key": "err.kind.other" })
        );
        let back: RestoreDataReply = serde_json::from_value(wire(&super::restore_write_failed(
            &io(std::io::ErrorKind::PermissionDenied, "/x"),
        )))
        .expect("读回");
        assert_eq!(
            back.reason,
            Some(hm_core::types::UiText::key("err.kind.perm"))
        );
    }

    /// 审阅 A03 跟进：`includeReplays: false`（设置页取消勾选「备份包含回放片段」）的备份包不含 `replays/`；
    /// 缺省（`true`）照旧带上回放片段。
    #[test]
    fn backup_without_replays_leaves_the_replays_tree_out() {
        let dir = tempfile::tempdir().expect("临时目录");
        std::fs::create_dir_all(dir.path().join("replays")).expect("mkdir");
        std::fs::write(dir.path().join("replays").join("a.log.gz"), b"gz-a").expect("写片段");
        std::fs::write(dir.path().join("arena.json"), "{\"runs\":[]}").expect("写");
        let copied = |v: &serde_json::Value| -> Vec<String> {
            v["copied"]
                .as_array()
                .expect("copied")
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_owned)
                .collect()
        };
        let out_dir = tempfile::tempdir().expect("目标目录");
        let without = run_backup_replays(out_dir.path(), dir.path(), "9.9.9", false);
        assert_eq!(without["ok"], json!(true), "{without}");
        assert!(
            copied(&without).iter().any(|n| n == "arena.json"),
            "{without}"
        );
        assert!(
            copied(&without).iter().all(|n| !n.starts_with("replays")),
            "不带回放片段：{without}"
        );
        let pkg = std::path::PathBuf::from(without["path"].as_str().expect("path"));
        assert!(pkg.join("arena.json").is_file(), "{}", pkg.display());
        assert!(!pkg.join("replays").exists(), "包里没有回放目录");
        // 缺省照旧带（另起目标目录，免得同一毫秒的包名相撞）
        let out_dir = tempfile::tempdir().expect("目标目录");
        let with = run_backup_replays(out_dir.path(), dir.path(), "9.9.9", true);
        assert!(
            copied(&with).iter().any(|n| n == "replays/a.log.gz"),
            "缺省带回放片段：{with}"
        );
    }

    /// 整树里的链接（Windows 上是目录联接，不需要提权）不进包：回包的 `skippedLinks` 列出它的相对路径，
    /// 渲染层据此在「备份完成」里提一句；没有链接时不写这个键（见 `backup_reply_matches_the_hand_built_json`）。
    #[cfg(any(windows, unix))]
    #[test]
    fn backup_reply_lists_links_left_out_of_the_trees() {
        let root = tempfile::tempdir().expect("临时目录");
        let user_data = root.path().join("userData");
        let outside = root.path().join("outside");
        std::fs::create_dir_all(user_data.join("skins")).expect("mkdir");
        std::fs::create_dir_all(&outside).expect("mkdir");
        std::fs::write(outside.join("bg.png"), b"elsewhere").expect("写");
        std::fs::write(user_data.join("arena.json"), "{\"runs\":[]}").expect("写");
        let link = user_data.join("skins").join("external");
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &link).expect("符号链接");
        #[cfg(windows)]
        {
            let made = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&outside)
                .output()
                .expect("mklink");
            assert!(
                made.status.success(),
                "{}",
                String::from_utf8_lossy(&made.stderr)
            );
        }
        let out = run_backup(&root.path().join("backup"), &user_data, "9.9.9");
        assert_eq!(out["ok"], json!(true), "{out}");
        assert_eq!(out["skippedLinks"], json!(["skins/external"]), "{out}");
        let pkg = std::path::PathBuf::from(out["path"].as_str().expect("path"));
        assert!(!pkg.join("skins/external").exists(), "链接不进包");
        #[cfg(windows)]
        std::fs::remove_dir(&link).expect("删联接");
        #[cfg(unix)]
        std::fs::remove_file(&link).expect("删链接");
    }

    /// 审阅 A01 收尾：坏备份目录（正文解析不了 / 清单读不懂）→ `{ ok: false, error: "invalid", reason }`，不是 `write`；
    /// `reason` 按缺陷类别给 `restore.defect.*`、带出问题文件名；不排重启、不留暂存与标记。
    #[test]
    fn restore_rejects_a_corrupt_backup_as_invalid() {
        let root = tempfile::tempdir().expect("临时目录");
        let ud = root.path().join("userData");
        let src = root.path().join("src");
        std::fs::create_dir_all(&ud).expect("mkdir");
        std::fs::create_dir_all(&src).expect("mkdir");
        std::fs::write(src.join("matches.json"), "{not json").expect("写坏正文");
        let published = run_backup(&root.path().join("backup"), &src, "9.9.9");
        let bk = std::path::PathBuf::from(published["path"].as_str().expect("path"));
        let out = restore_backup_blocking(&bk, &ud);
        assert_eq!(
            wire(&out),
            json!({
                "ok": false,
                "error": "invalid",
                "reason": {
                    "key": "restore.defect.body",
                    "vars": { "file": { "raw": "matches.json" } }
                }
            })
        );
        assert_eq!(out.restarting, None, "校验不过不排重启");
        assert!(
            !ud.join(hm_data::fs::restore::RESTORE_MARKER_FILE).exists(),
            "校验不过不写恢复标记"
        );
        assert!(
            !ud.join(hm_data::fs::restore::RESTORE_STAGING_DIR).exists(),
            "校验不过不留暂存"
        );
        let back: RestoreDataReply = serde_json::from_value(wire(&out)).expect("读回");
        assert_eq!(back, out);
        // 清单读不懂 → manifest 类，不带文件名
        std::fs::write(bk.join("matches.json"), "[]").expect("改好正文");
        std::fs::write(bk.join("manifest.json"), "not json").expect("写坏清单");
        assert_eq!(
            wire(&restore_backup_blocking(&bk, &ud)),
            json!({ "ok": false, "error": "invalid", "reason": { "key": "restore.defect.manifest" } })
        );
    }

    /// 四类缺陷各有各的短因键；带得出文件名的（缺失 / 不配套 / 正文损坏）都带 `{file}`。
    #[test]
    fn restore_invalid_reason_names_the_defect_and_the_file() {
        use hm_data::fs::backup_verify::BackupDefect;
        let reason = |d: BackupDefect| wire(&super::restore_invalid(&d))["reason"].clone();
        let file = |key: &str, f: &str| json!({ "key": key, "vars": { "file": { "raw": f } } });
        assert_eq!(
            reason(BackupDefect::Manifest {
                detail: "format 缺失".into()
            }),
            json!({ "key": "restore.defect.manifest" })
        );
        assert_eq!(
            reason(BackupDefect::Missing {
                file: "decks.json".into()
            }),
            file("restore.defect.missing", "decks.json")
        );
        assert_eq!(
            reason(BackupDefect::Mismatch {
                file: "skins/a/bg.png".into(),
                detail: "sha256 不符".into()
            }),
            file("restore.defect.mismatch", "skins/a/bg.png")
        );
        assert_eq!(
            reason(BackupDefect::Body {
                file: "arena.json".into(),
                detail: "顶层不是数组".into()
            }),
            file("restore.defect.body", "arena.json")
        );
        assert_eq!(
            wire(&super::restore_invalid(&BackupDefect::Manifest {
                detail: String::new()
            }))["error"],
            "invalid"
        );
    }

    /// `clear-matches`：契约回包与原 `serde_json::to_value(ClearMatchesResult)` **逐字节**相同（成功 / 失败两种、
    /// 每个可选字段都有值与都缺省两种）。
    #[test]
    fn clear_matches_reply_is_byte_identical_to_the_store_result() {
        use hm_data::matches::clear::{ClearMatchesError, ClearMatchesResult};
        // 以 `failed()` 打底：存储层给结果加字段时这里照样编得过，逐字节比对会因新键没搬进回包而红
        let full = ClearMatchesResult {
            backup_path: Some(std::path::PathBuf::from("/ud/backups/a")),
            backups: Some(vec![
                std::path::PathBuf::from("/ud/backups/a"),
                std::path::PathBuf::from("/ud/matches.json.wal"),
            ]),
            steps: Some(vec!["backup".to_string(), "clear".to_string()]),
            detail: Some("boom".to_string()),
            undo_backup: Some(std::path::PathBuf::from("/ud/backups/a")),
            ..ClearMatchesResult::failed(ClearMatchesError::Write)
        };
        let ok = ClearMatchesResult {
            ok: true,
            cleared: 2,
            error: None,
            ..ClearMatchesResult::failed(ClearMatchesError::Write)
        };
        let cases = [
            full,
            ok,
            ClearMatchesResult::failed(ClearMatchesError::Backup),
            ClearMatchesResult::failed(ClearMatchesError::Flush),
        ];
        for result in cases {
            let legacy = wire_text(&result);
            let reply = IpcReply::Data(super::clear_matches_reply(result));
            assert_eq!(wire_text(&reply), legacy);
            let back: IpcReply<ClearMatchesReply> = serde_json::from_str(&legacy).expect("读回");
            assert_eq!(back, reply);
        }
    }
}

/// 备份占用上限（用户 2026-10-11 裁定）：入参校验、回包形状（上限换算的用例随函数在 `stores::backup_quota`）。清点 / 清理本身的用例在 hm-data。
#[cfg(test)]
mod quota_tests {
    use super::{apply_backup_quota, delete_backups_blocking, parse_backup_names};
    use hm_contract::ipc::{BackupDataReply, IpcErrorCode};
    use serde_json::json;

    #[test]
    fn delete_backups_names_must_be_a_string_array() {
        assert_eq!(
            parse_backup_names(Some(&json!(["a", "b"]))),
            Some(vec!["a".into(), "b".into()])
        );
        assert_eq!(parse_backup_names(Some(&json!([]))), Some(Vec::new()));
        for bad in [
            json!("a"),
            json!(null),
            json!({ "a": 1 }),
            json!(["a", 1]),
            json!([null]),
        ] {
            assert_eq!(parse_backup_names(Some(&bad)), None, "{bad}");
        }
        assert_eq!(parse_backup_names(None), None);
    }

    #[test]
    fn delete_backups_names_rejected_by_hm_data_reply_invalid() {
        let dir = tempfile::tempdir().expect("临时目录");
        // 路径穿越 / 不在清单的包名：hm-data 整体拒绝、一个都不删，回 invalid + 短因
        for name in ["../settings.json", "", "no-such-backup"] {
            let out = delete_backups_blocking(dir.path(), &[name.to_string()], 0);
            let v = serde_json::to_value(&out).expect("序列化");
            assert_eq!(v["ok"], json!(false), "{name}");
            assert_eq!(v["error"], json!("invalid"), "{name}");
            assert!(v.get("reason").is_some(), "{name}：{v}");
            assert!(
                v.get("deleted").is_none() && v.get("usage").is_none(),
                "{v}"
            );
        }
        // 空名单：删 0 个，照常回统计（error: null）
        let v = serde_json::to_value(delete_backups_blocking(dir.path(), &[], 0)).expect("序列化");
        assert_eq!(
            (v["ok"].clone(), v["error"].clone()),
            (json!(true), json!(null))
        );
        assert_eq!(v["deleted"], json!([]));
        assert_eq!(v["usage"]["capBytes"], json!(0));
        assert_eq!(v["usage"]["packages"], json!([]));
    }

    #[test]
    fn backup_reply_carries_over_cap_and_pruned() {
        let dir = tempfile::tempdir().expect("临时目录");
        // 失败的回包原样返回，不清理；默认值（overCap false / pruned 0）不写出，线上字节与加字段前相同
        let failed =
            apply_backup_quota(BackupDataReply::failed(IpcErrorCode::Write), dir.path(), 1);
        let v = serde_json::to_value(&failed).expect("序列化");
        assert_eq!(v, json!({ "ok": false, "copied": [], "error": "write" }));
        // 成功：空目录下不限额 = 不超限、没清理，同样不写这两个键
        let ok = BackupDataReply::published("p".into(), vec!["matches.json".into()]);
        let v = serde_json::to_value(apply_backup_quota(ok, dir.path(), 0)).expect("序列化");
        assert_eq!(
            v,
            json!({ "ok": true, "copied": ["matches.json"], "path": "p" })
        );
        // serde 缺省：老形状（没有 overCap / pruned）照读
        let old: BackupDataReply =
            serde_json::from_value(json!({ "ok": true, "copied": [], "path": "p" })).expect("读回");
        assert!(!old.over_cap && old.pruned == 0);
    }

    /// 超限：自动清理较旧的自动备份后仍超上限，回包追加 `"overCap":true,"pruned":n`（键在 `path` 之后）。
    #[test]
    fn backup_reply_over_cap_writes_over_cap_and_pruned() {
        let dir = tempfile::tempdir().expect("临时目录");
        let root = hm_data::fs::backup::backups_dir(dir.path());
        // 三份恢复前自动备份（同一类，旧 → 新）各 10 字节；上限 1 字节：最新一份按「每类留最新」不删 → 删 2 份仍超限
        for day in ["01", "02", "03"] {
            let pkg = root.join(format!(
                "hearthmate-backup-2026-10-{day}T00-00-00-000Z-pre-restore"
            ));
            std::fs::create_dir_all(&pkg).expect("建备份包");
            std::fs::write(pkg.join("matches.json"), [b'x'; 10]).expect("写数据文件");
        }
        let ok = BackupDataReply::published("p".into(), vec!["matches.json".into()]);
        let reply = apply_backup_quota(ok, dir.path(), 1);
        assert!(reply.over_cap && reply.pruned == 2, "{reply:?}");
        assert_eq!(
            serde_json::to_string(&reply).expect("序列化"),
            r#"{"ok":true,"copied":["matches.json"],"path":"p","overCap":true,"pruned":2}"#
        );
        let back: BackupDataReply =
            serde_json::from_value(serde_json::to_value(&reply).expect("序列化")).expect("读回");
        assert_eq!(back, reply);
    }
}
