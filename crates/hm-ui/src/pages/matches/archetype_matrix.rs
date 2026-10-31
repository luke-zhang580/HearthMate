//! 「原型对阵」卡 `#matches-archetype-matrix`（WP-4A / PR-02 + 刷新原型库 PR-01，M-06；对照
//! `src/renderer/src/appMatches/archetypeMatrix.ts`）。
//!
//! - 矩阵：行 = 对手原型（宿主按当前原型库与界面语言解析名字），列 = 我的卡组（同牌表合并），格 = 胜负与胜率；
//!   自己拉 `get-archetype-matrix`，入参 = `MatchesCtx.query`（十项筛选）+ `includeArchived`，与战绩摘要同范围。
//!   筛选 / 范围 / 战绩版本（`MatchesCtx.rev`）变化即重拉（口径见 [`matrix_due`]），序号丢弃乱序旧响应；失败保留上一份并
//!   `bridge::report_error`。手上没有矩阵时三态之一：在途骨架、失败错误态 +「重试」、拉到了但范围里没有构筑对战
//!   出空态（IR2-E-28）；已有一份时重拉不闪骨架。
//! - 刷新：`refresh-archetypes { action: "draft" }` 先出草稿（不改原型库），用户确认才 `apply`；云统计关着时按钮
//!   置灰并说明原因（D-11）；当前库是应用内刷新生成的才出「恢复原型库」。
//! - 只有战棋局（摘要 `shareCard.bgOnly`，IR2-E-23）时整卡收起（TS 在 `appMatches.ts` 里切这张卡的 `.hidden`）。
//!
//! 草稿报告照 TS 用说明框（`feedback::show_info`，`#hm-info`：正文含来源 / 摘要 / 补丁 / 新增 / 疑似过期 / 未收录 /
//! 查不到的核心卡，动作「确认写入」）；没有说明框宿主时走 TS 自带的降级路径——确认框只写摘要句
//! （`matrix.draft.summary`），确认后同样 `apply`。
//! 格内胜率、色阶、样本少读宿主 `ArchetypeMatrixRow.cellViews` / `totalView` 与阈值 `ArchetypeMatrix.thinMin`
//! （r10 补缺，hm-data `archetypes::matrix`），前端不再算 `round(w / (w + l) × 100)`、不比 56 / 45 / 5。

use std::cell::{Cell, RefCell};
use std::sync::Arc;

use hm_contract::ipc::{
    ArchetypeLibraryInfo, ArchetypeMatrix, ArchetypeMatrixDeck, ArchetypeMatrixRow,
    ArchetypeOrigin, ArchetypeRefreshReply, ArchetypeRefreshReport, IpcReply,
};
use hm_contract::match_views::ArchetypeCellVM;
use hm_contract::types::MatchSummaryBucket;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;

use super::{MatchQuery, MatchesCtx};
use crate::app::use_app;
use crate::bridge::{self, BridgeError};
use crate::feedback::{confirm, show_info, toast, ConfirmSpec, InfoAction, InfoBody, ToastKind};
use crate::i18n::{I18n, Tr};
use crate::pages::{icon, t_enum, wire_str};

/* ───────────────────────── 拉取 ───────────────────────── */

/// 页外底账的非响应式部分（TS 模块级 `mx.seq`）：拉不拉见 [`matrix_due`]。
struct MatrixMemory {
    /// 拉取序号：筛选连改时丢弃乱序到达的旧结果
    seq: u64,
    /// 矩阵上一次对齐到的（战绩版本, 筛选, 含归档）；`None` = 本页还没挂载过
    synced: Option<MatrixKey>,
}

thread_local! {
    static REVEAL_LIBRARY: Cell<bool> = const { Cell::new(false) };
    static MEMORY: RefCell<MatrixMemory> = const {
        RefCell::new(MatrixMemory { seq: 0, synced: None })
    };
    /// 矩阵 / 在途 / 失败三项（TS `mx.data` / `loading` / `failed`；TS 的 DOM 常驻，回包随时落到卡上）：放页外底账、
    /// 不挂页面 Owner，页面直接读它（[`MatrixStore::kept`]，同 deck.rs `OPP_MSG`）。R14-X1：此前挂载时把底账复制进页内
    /// 信号，在途时切走再切回、回包晚于重挂才到，只写进底账与旧页已释放的信号，新页卡在骨架或上一次的筛选。
    static DATA: ArcRwSignal<Option<Arc<ArchetypeMatrix>>> = ArcRwSignal::new(None);
    static LOADING: ArcRwSignal<bool> = ArcRwSignal::new(false);
    static FAILED: ArcRwSignal<bool> = ArcRwSignal::new(false);
}

pub(super) fn reveal_library() {
    REVEAL_LIBRARY.with(|flag| flag.set(true));
}

/// 决定矩阵要不要重拉的三项：`MatchesCtx.rev`（首页每成功一次 +1）、十项筛选、「含归档」。
#[derive(Clone, Debug, PartialEq)]
struct MatrixKey {
    rev: u64,
    filter: MatchQuery,
    include_archived: bool,
}

/// 这一轮要不要拉矩阵（N-1 残余分支，LOG-r12 NEW-r12-mainstate-03），并把基准更新成 `now`。对照 TS 的两处调用：
/// - 首页拉取成功（`appMatches.ts:707`）：`rev` 变了即拉；
/// - 改筛选 / 统计范围（`:753` `bumpMatchFilters`）：立刻拉，**不看首页成功过没有**——首页首拉失败或还在途时改筛选，
///   TS 照样出矩阵（此前 hm-ui 在 `rev == 0` 时一律不拉）；
/// - 切页再切回：TS 的 DOM 常驻、不是一次拉取；WASM 页面重挂时 Effect 首跑，三项与上次对齐的相同就不拉（此前进页即重拉，
///   多一次 IPC）。不在本页期间首页又成功过（在途请求切页后才到，或回页补拉）时 `rev` 不同，照拉；
/// - 首次挂载且首页还没成功过（`rev == 0`）：只记基准，等首页成功或筛选变化（N-1 主分支，`:707` 之前不拉）。
fn matrix_due(synced: &mut Option<MatrixKey>, now: MatrixKey) -> bool {
    let due = synced.as_ref().map_or(now.rev != 0, |prev| *prev != now);
    *synced = Some(now);
    due
}

/// 页面句柄（`Copy`）：接页外底账 `DATA` / `LOADING` / `FAILED`（不复制），切页只销毁句柄、状态留在底账里。
#[derive(Clone, Copy)]
struct MatrixStore {
    data: RwSignal<Option<Arc<ArchetypeMatrix>>>,
    /// 有请求在途
    loading: RwSignal<bool>,
    /// 最近一次拉取失败（IPC 拒绝 / 回包形状不对）
    failed: RwSignal<bool>,
}

impl MatrixStore {
    fn kept() -> Self {
        Self {
            data: DATA.with(|s| RwSignal::from(s.clone())),
            loading: LOADING.with(|s| RwSignal::from(s.clone())),
            failed: FAILED.with(|s| RwSignal::from(s.clone())),
        }
    }
}

/// 发起一次拉取：序号 +1、底账置在途；返回本次序号。
fn begin_fetch() -> u64 {
    let seq = MEMORY.with_borrow_mut(|m| {
        m.seq += 1;
        m.seq
    });
    LOADING.with(|s| s.set(true));
    seq
}

/// 落一次回包（`fresh` = 拿到的矩阵，`None` = 失败；失败保留上一份）。只写页外底账：此刻挂着的页面——哪怕是在途时切走
/// 再切回、新挂的那一页——直接读它（R14-X1）。被更新的请求取代时什么都不写、返回 `false`（同 TS
/// `if (mySeq !== mx.seq) return`）。
fn settle_fetch(seq: u64, fresh: Option<Arc<ArchetypeMatrix>>) -> bool {
    if MEMORY.with_borrow(|m| m.seq != seq) {
        return false;
    }
    let failed = fresh.is_none();
    if !failed {
        DATA.with(|s| s.set(fresh));
    }
    FAILED.with(|s| s.set(failed));
    LOADING.with(|s| s.set(false));
    true
}

/// `get-archetype-matrix` 的 `query`：十项筛选平铺 + `includeArchived`（同 `get-match-summary`）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MatrixQuery<'a> {
    #[serde(flatten)]
    filter: &'a MatchQuery,
    include_archived: bool,
}

#[derive(Serialize)]
struct MatrixArgs<'a> {
    query: MatrixQuery<'a>,
}

/// 拉一份矩阵（`refreshArchetypeMatrix`）。结果只写页外底账（[`settle_fetch`]）：回包到时页面可能已切走、或已重挂成
/// 新的一页，不写任何一页的句柄。
async fn refetch(filter: MatchQuery, include_archived: bool) {
    let seq = begin_fetch();
    let args = MatrixArgs {
        query: MatrixQuery {
            filter: &filter,
            include_archived,
        },
    };
    let res = bridge::cmd_reply_with(
        "get_archetype_matrix",
        &args,
        crate::tree_de::archetype_matrix,
    )
    .await;
    let (fresh, error) = match res {
        Ok(IpcReply::Data(data)) => (Some(Arc::new(data)), None),
        // 越权等失败信封：当没拿到，照样落日志
        Ok(IpcReply::Failed(r)) => (
            None,
            Some(BridgeError::Rejected(r.error.unwrap_or_default())),
        ),
        Err(err) => (None, Some(err)),
    };
    // 被更新的请求取代：既不改数据也不报错
    if !settle_fetch(seq, fresh) {
        return;
    }
    if let Some(err) = error {
        bridge::report_error("get_archetype_matrix", &err);
    }
}

/// 按页面当前的筛选重拉（重试 / 写入 / 恢复之后）；页面已切走（信号已释放）时不拉。
async fn refetch_current(env: Env) {
    let (Some(filter), Some(include_archived)) = (
        env.mc.query.try_get_untracked(),
        env.mc.include_archived.try_get_untracked(),
    ) else {
        return;
    };
    refetch(filter, include_archived).await;
}

/* ───────────────────────── 纯函数：矩阵模型 ───────────────────────── */

fn deck_label(tr: Tr, d: &ArchetypeMatrixDeck) -> String {
    if d.other == Some(true) {
        return tr.t("matrix.otherDecks")();
    }
    if let Some(name) = d.name.as_deref().filter(|n| !n.is_empty()) {
        return name.to_owned();
    }
    match d.klass.as_deref().filter(|k| !k.is_empty()) {
        Some(klass) => t_enum(tr, "class", Some(klass)),
        None => tr.t("matrix.noDeck")(),
    }
}

fn row_label(tr: Tr, r: &ArchetypeMatrixRow) -> String {
    if r.id.is_empty() {
        tr.t("matrix.unknownRow")()
    } else if r.name.is_empty() {
        r.id.clone()
    } else {
        r.name.clone()
    }
}

/// 原型库来源行（D-11：写明来源与授权状态）。
fn library_text(tr: Tr, lib: Option<&ArchetypeLibraryInfo>) -> String {
    let Some(lib) = lib.filter(|l| l.count > 0) else {
        return tr.t("matrix.library.none")();
    };
    let vars = [("patch", lib.patch.as_deref().unwrap_or("—"))];
    // 每个分支都以字面键调 fmt_plural：i18n 审计按调用点认 `<键>.one` 等复数变体（r15b NEW-ci-03）
    match lib.origin {
        ArchetypeOrigin::None => tr.t("matrix.library.none")(),
        ArchetypeOrigin::Bundled => tr.fmt_plural("matrix.library.bundled", lib.count, &vars),
        ArchetypeOrigin::User => tr.fmt_plural("matrix.library.user", lib.count, &vars),
        ArchetypeOrigin::Refreshed => tr.fmt_plural("matrix.library.refreshed", lib.count, &vars),
    }
}

/// 格说明（`cellTip`）：胜率读宿主投影，没有（没有分出胜负 / 旧宿主）写「—」。
fn cell_tip(tr: Tr, deck: &str, arch: &str, b: &MatchSummaryBucket, rate: Option<i64>) -> String {
    let (w, l) = (b.w.to_string(), b.l.to_string());
    let rate = rate.map_or_else(|| "—".to_owned(), |r| r.to_string());
    tr.fmt(
        "matrix.cellTip",
        &[
            ("deck", deck),
            ("arch", arch),
            ("w", w.as_str()),
            ("l", l.as_str()),
            ("rate", rate.as_str()),
        ],
    )
}

/// 一格（`fillBucketCell`）。
#[derive(Clone, Debug, PartialEq)]
struct CellModel {
    /// `W-L` / `W-L-T`；`None` = 没有对局（写「—」挂 `.matrix-empty-cell`，不挂说明）
    record: Option<String>,
    /// 胜率文本与三档色阶类（宿主 `rateTone` 的线上字面量）
    rate: Option<(String, String)>,
    /// 样本少时的 ○ 标记文本（`state.sampleN`）
    thin: Option<String>,
    tip: Option<String>,
    /// 合计列（`.matrix-total`）
    total: bool,
}

/// `view` 是宿主给这一格的展示投影；`thin_min` 是宿主的样本少阈值（只进说明文字）。
fn cell_model(
    tr: Tr,
    b: &MatchSummaryBucket,
    view: Option<&ArchetypeCellVM>,
    tip: String,
    total: bool,
    thin_min: i64,
) -> CellModel {
    if b.total == 0 {
        return CellModel {
            record: None,
            rate: None,
            thin: None,
            tip: None,
            total,
        };
    }
    let record = if b.tied != 0 {
        format!("{}-{}-{}", b.w, b.l, b.tied)
    } else {
        format!("{}-{}", b.w, b.l)
    };
    let rate = view.and_then(|v| {
        v.rate
            .map(|r| (format!("{r}%"), wire_str(&v.rate_tone).unwrap_or_default()))
    });
    let is_thin = view.is_some_and(|v| v.thin);
    let (thin, tip) = if is_thin {
        let (n, min) = (b.total.to_string(), thin_min.to_string());
        (
            Some(tr.fmt("state.sampleN", &[("n", n.as_str())])),
            format!(
                "{tip}\n{}",
                tr.fmt("matrix.thinTip", &[("min", min.as_str())])
            ),
        )
    } else {
        (None, tip)
    };
    CellModel {
        record: Some(record),
        rate,
        thin,
        tip: Some(tip),
        total,
    }
}

/// 一行（`buildRow`）。
#[derive(Clone, Debug, PartialEq)]
struct RowModel {
    /// 未识别行（`.matrix-unknown`）
    unknown: bool,
    label: String,
    /// 原型职业（`.hint.matrix-klass`）
    klass: Option<String>,
    /// 有回填 / 存疑 / 未识别说明：挂 `?` 形状标记
    noted: bool,
    /// 行头说明（名字 + 各条说明，换行分隔）
    tip: String,
    cells: Vec<CellModel>,
}

/// `deck_labels` 与 `decks` 逐列对齐；宿主少给的格按空桶补（投影缺省时不写胜率、不标样本少）。
fn row_model(tr: Tr, deck_labels: &[String], r: &ArchetypeMatrixRow, thin_min: i64) -> RowModel {
    let label = row_label(tr, r);
    let mut notes = Vec::new();
    if r.backfilled > 0 {
        let n = r.backfilled.to_string();
        notes.push(tr.fmt("matrix.rowBackfilled", &[("n", n.as_str())]));
    }
    if r.ambiguous > 0 {
        let n = r.ambiguous.to_string();
        notes.push(tr.fmt("matrix.rowAmbiguous", &[("n", n.as_str())]));
    }
    if r.id.is_empty() {
        notes.push(tr.t("matrix.unknownTip")());
    }
    let tip = std::iter::once(label.as_str())
        .chain(notes.iter().map(String::as_str))
        .collect::<Vec<_>>()
        .join("\n");
    let empty = MatchSummaryBucket::default();
    let views = r.cell_views.as_deref().unwrap_or_default();
    let mut cells: Vec<CellModel> = deck_labels
        .iter()
        .enumerate()
        .map(|(i, deck)| {
            let b = r.cells.get(i).unwrap_or(&empty);
            let view = views.get(i);
            let tip = cell_tip(tr, deck, &label, b, view.and_then(|v| v.rate));
            cell_model(tr, b, view, tip, false, thin_min)
        })
        .collect();
    let total_label = tr.t("matrix.colTotal")();
    let total_view = r.total_view.as_ref();
    let total_tip = cell_tip(
        tr,
        &total_label,
        &label,
        &r.total,
        total_view.and_then(|v| v.rate),
    );
    cells.push(cell_model(
        tr, &r.total, total_view, total_tip, true, thin_min,
    ));
    RowModel {
        unknown: r.id.is_empty(),
        klass: r
            .klass
            .as_deref()
            .filter(|k| !k.is_empty())
            .map(|k| t_enum(tr, "class", Some(k))),
        noted: !notes.is_empty(),
        tip,
        label,
        cells,
    }
}

/// 表格（有构筑对战时）。
#[derive(Clone, Debug, PartialEq)]
struct TableModel {
    /// 表头：首列「对手原型」、各卡组（文本, 说明）、末列「合计」
    first: String,
    decks: Vec<(String, String)>,
    total: String,
    rows: Vec<RowModel>,
    /// `#matrix-summary`
    summary: String,
}

fn table_model(tr: Tr, data: &ArchetypeMatrix) -> Option<TableModel> {
    if data.total <= 0 {
        return None;
    }
    let labels: Vec<String> = data.decks.iter().map(|d| deck_label(tr, d)).collect();
    let decks = labels
        .iter()
        .zip(&data.decks)
        .map(|(label, d)| {
            let n = d.games.to_string();
            let games = tr.fmt("matrix.deckGames", &[("n", n.as_str())]);
            (label.clone(), format!("{label} · {games}"))
        })
        .collect();
    let (total, identified, backfilled) = (
        data.total.to_string(),
        data.identified.to_string(),
        data.backfilled.to_string(),
    );
    Some(TableModel {
        first: tr.t("matrix.colArchetype")(),
        decks,
        total: tr.t("matrix.colTotal")(),
        rows: data
            .rows
            .iter()
            .map(|r| row_model(tr, &labels, r, data.thin_min.unwrap_or_default()))
            .collect(),
        summary: tr.fmt(
            "matrix.summary",
            &[
                ("total", total.as_str()),
                ("identified", identified.as_str()),
                ("backfilled", backfilled.as_str()),
            ],
        ),
    })
}

/* ───────────────────────── 刷新原型库（PR-01） ───────────────────────── */

/// 失败码 → 文案（逐条字面键）。
fn refresh_error_text(d: &I18n, code: &str) -> String {
    match code {
        "cloudDisabled" => d.text("matrix.err.cloudDisabled"),
        "cardsNotReady" => d.text("matrix.err.cardsNotReady"),
        "fetchFailed" => d.text("matrix.err.fetchFailed"),
        "writeFailed" => d.text("matrix.err.writeFailed"),
        "stale" => d.text("matrix.err.stale"),
        "noDraft" => d.text("matrix.err.noDraft"),
        "notRefreshed" => d.text("matrix.err.notRefreshed"),
        other => d.format("matrix.err.generic", &[("code", other)]),
    }
}

/// 草稿摘要句（`matrix.draft.summary`）。
fn draft_summary(d: &I18n, r: &ArchetypeRefreshReport) -> String {
    let (local, cloud, added, skipped) = (
        r.local_count.to_string(),
        r.cloud_count.to_string(),
        r.additions.len().to_string(),
        r.skipped.len().to_string(),
    );
    d.format_plural(
        "matrix.draft.summary",
        r.local_count,
        &[
            ("local", local.as_str()),
            ("cloud", cloud.as_str()),
            ("added", added.as_str()),
            ("skipped", skipped.as_str()),
        ],
    )
}

/* ───────────── 草稿报告正文（说明框，TS `buildDraftBody`） ───────────── */

/// 草稿报告的一块正文。
#[derive(Clone, Debug, PartialEq)]
enum DraftBlock {
    /// 段落（`hint` = `p.hint` 次要说明）
    Para { text: String, hint: bool },
    /// 小节标题 `h3` + `ul.matrix-draft-list`（空表整节不出，TS `listSection`）
    List { title: String, items: Vec<String> },
}

/// 未收录原因 → 文案（逐条字面键，TS `skipReasonText`）。
fn skip_reason_text(d: &I18n, reason: hm_contract::ipc::DraftSkipReason) -> String {
    use hm_contract::ipc::DraftSkipReason as R;
    match reason {
        R::Detail => d.text("matrix.draft.skip.detail"),
        R::Class => d.text("matrix.draft.skip.class"),
        R::Cores => d.text("matrix.draft.skip.cores"),
        R::Invalid => d.text("matrix.draft.skip.invalid"),
    }
}

/// 局数（云端按场均折算的浮点）写成 `String(Math.round(x))`。
fn games_text(x: f64) -> String {
    crate::pages::js_num(crate::pages::js_round(x))
}

/// 草稿报告正文（TS `buildDraftBody`）：来源（D-11）→ 摘要 → 补丁变化 → 新增 / 疑似过期 / 未收录 /
/// 查不到的核心卡 → 明细拉取失败 → 确认说明。
fn draft_blocks(d: &I18n, r: &ArchetypeRefreshReport) -> Vec<DraftBlock> {
    let para = |text: String, hint: bool| DraftBlock::Para { text, hint };
    let mut out = vec![
        para(
            d.format(
                "matrix.draft.source",
                &[
                    ("source", r.source.as_str()),
                    ("format", r.slice.format.as_str()),
                    ("rank", r.slice.rank.as_str()),
                    ("time", r.slice.time.as_str()),
                ],
            ),
            true,
        ),
        para(draft_summary(d, r), false),
    ];
    let upstream = r
        .upstream_patch
        .as_deref()
        .filter(|up| !up.is_empty() && r.base_patch.as_deref() != Some(*up));
    if let Some(up) = upstream {
        let from = r.base_patch.as_deref().unwrap_or("—");
        out.push(para(
            d.format("matrix.draft.patch", &[("from", from), ("to", up)]),
            false,
        ));
    }
    if r.additions.is_empty() {
        out.push(para(d.text("matrix.draft.noAdditions"), false));
    }
    let unknown = d.text("misc.unknown");
    let added = r.additions.iter().map(|a| {
        let klass = d.enum_text("class", Some(a.klass.as_str()), &unknown);
        let games = games_text(a.total_games);
        let cards = a
            .core_cards
            .iter()
            .map(|c| c.name.as_deref().unwrap_or(c.id.as_str()))
            .collect::<Vec<_>>()
            .join(" / ");
        d.format(
            "matrix.draft.addedItem",
            &[
                ("name", a.name.as_str()),
                ("klass", klass.as_str()),
                ("games", games.as_str()),
                ("cards", cards.as_str()),
            ],
        )
    });
    let stale = r.report.likely_stale.iter().map(|s| {
        match s.name_en.as_deref().filter(|n| !n.is_empty()) {
            Some(name) => d.format(
                "matrix.draft.staleItem",
                &[("id", s.id.as_str()), ("name", name)],
            ),
            None => s.id.clone(),
        }
    });
    let skipped = r.skipped.iter().map(|s| {
        let games = games_text(s.total_games);
        let reason = skip_reason_text(d, s.reason);
        d.format(
            "matrix.draft.skippedItem",
            &[
                ("name", s.name.as_str()),
                ("games", games.as_str()),
                ("reason", reason.as_str()),
            ],
        )
    });
    let unknown_cards = r
        .report
        .unknown_core_cards
        .iter()
        .map(|u| format!("{}: {}", u.archetype_id, u.card_id));
    let lists: [(&str, Vec<String>); 4] = [
        ("matrix.draft.added", added.collect()),
        ("matrix.draft.stale", stale.collect()),
        ("matrix.draft.skipped", skipped.collect()),
        ("matrix.draft.unknownCards", unknown_cards.collect()),
    ];
    for (key, items) in lists {
        if !items.is_empty() {
            out.push(DraftBlock::List {
                title: d.text(key),
                items,
            });
        }
    }
    if !r.detail_failures.is_empty() {
        let n = r.detail_failures.len() as i64;
        out.push(para(d.format_plural("matrix.draft.failures", n, &[]), true));
    }
    out.push(para(d.text("matrix.draft.confirmNote"), true));
    out
}

/// 把草稿报告铺进说明框正文。
fn render_draft(body: &InfoBody, blocks: &[DraftBlock]) {
    for block in blocks {
        match block {
            DraftBlock::Para { text, hint } => {
                body.paragraph(text, if *hint { "hint" } else { "" })
            }
            DraftBlock::List { title, items } => {
                body.heading(title, "");
                body.list("matrix-draft-list", items);
            }
        }
    }
}

/// 回包的失败码：失败信封给 `Some(code)`，其余（报告 / 已写入 / 已撤销）`None`。
fn reply_error(reply: &ArchetypeRefreshReply) -> Option<&str> {
    match reply {
        ArchetypeRefreshReply::Failed(r) if !r.ok => Some(r.error.as_deref().unwrap_or_default()),
        _ => None,
    }
}

/// 回包在树上按变体试（[`bridge::decode_archetype_refresh`]，不经 derive 的 untagged 缓冲，r15-size-main）。
async fn refresh_cmd(payload: serde_json::Value) -> Result<ArchetypeRefreshReply, BridgeError> {
    let reply = bridge::call(
        "refresh_archetypes",
        serde_json::json!({ "payload": payload }),
    )
    .await?;
    bridge::decode_archetype_refresh("refresh_archetypes", &reply)
}

/// 桥本身失败（宿主拒绝 / 回包解不开）：落日志 + 通用失败提示（TS 这里是未处理的 Promise 拒绝，静默）。
fn bridge_failed(env: Env, err: &BridgeError) {
    bridge::report_error("refresh_archetypes", err);
    toast(ToastKind::Err, refresh_error_text(&env.tr.now(), "ipc"));
}

#[derive(Clone, Copy)]
struct Env {
    tr: Tr,
    mc: MatchesCtx,
    refresh_busy: RwSignal<bool>,
    revert_busy: RwSignal<bool>,
}

/// 确认写入（`applyDraft`）。
async fn apply_draft(env: Env, draft_id: String) {
    let res = refresh_cmd(serde_json::json!({ "action": "apply", "draftId": draft_id })).await;
    let d = env.tr.now();
    match res {
        Ok(reply) => {
            if let Some(code) = reply_error(&reply) {
                toast(ToastKind::Err, refresh_error_text(&d, code));
                return;
            }
            let added = match reply {
                ArchetypeRefreshReply::Applied(a) => a.added,
                _ => 0,
            }
            .to_string();
            toast(
                ToastKind::Ok,
                d.format("matrix.applied", &[("n", added.as_str())]),
            );
            refetch_current(env).await;
        }
        Err(err) => bridge_failed(env, &err),
    }
}

/// 点「刷新原型库」（`startRefresh`）：生成草稿 → 给用户看摘要 → 确认才写入。
fn start_refresh(env: Env) {
    if env.refresh_busy.get_untracked() {
        return;
    }
    env.refresh_busy.set(true);
    spawn_local(async move {
        let res = refresh_cmd(serde_json::json!({ "action": "draft" })).await;
        env.refresh_busy.set(false);
        let reply = match res {
            Ok(reply) => reply,
            Err(err) => {
                bridge_failed(env, &err);
                return;
            }
        };
        let d = env.tr.now();
        if let Some(code) = reply_error(&reply) {
            toast(ToastKind::Err, refresh_error_text(&d, code));
            return;
        }
        let ArchetypeRefreshReply::Report(report) = reply else {
            return;
        };
        // 草稿报告给用户看，确认才写入（PR-01）：点刷新不会直接写库
        let title = d.text("matrix.draft.title");
        let blocks = draft_blocks(&d, &report);
        let draft_id = report.draft_id.clone();
        let shown = show_info(
            &title,
            |body| render_draft(body, &blocks),
            vec![InfoAction::new("matrix.draft.apply", true, move || {
                spawn_local(apply_draft(env, draft_id.clone()));
            })],
        );
        if shown {
            return;
        }
        // 没有说明框宿主：退回确认框，至少让用户看到摘要再决定（TS 同一降级）
        let ok = confirm(ConfirmSpec {
            title,
            body: draft_summary(&d, &report),
            confirm_label: d.text("matrix.draft.apply"),
            danger: false,
        })
        .await;
        if ok {
            apply_draft(env, report.draft_id).await;
        }
    });
}

/// 点「恢复原型库」（`revertLibrary`）：确认后撤销应用内刷新。
fn start_revert(env: Env) {
    if env.revert_busy.get_untracked() {
        return;
    }
    spawn_local(async move {
        let d = env.tr.now();
        let label = d.text("matrix.revert");
        let ok = confirm(ConfirmSpec {
            title: label.clone(),
            body: d.text("matrix.revertBody"),
            confirm_label: label,
            danger: false,
        })
        .await;
        if !ok {
            return;
        }
        env.revert_busy.set(true);
        let res = refresh_cmd(serde_json::json!({ "action": "revert" })).await;
        env.revert_busy.set(false);
        match res {
            Ok(reply) => {
                if let Some(code) = reply_error(&reply) {
                    toast(ToastKind::Err, refresh_error_text(&d, code));
                    return;
                }
                toast(ToastKind::Ok, d.text("matrix.reverted"));
                refetch_current(env).await;
            }
            Err(err) => bridge_failed(env, &err),
        }
    });
}

/* ───────────────────────── 视图 ───────────────────────── */

fn cell_view(c: CellModel) -> impl IntoView {
    let mut class = String::from("num matrix-cell");
    if c.record.is_none() {
        class.push_str(" matrix-empty-cell");
    }
    if c.thin.is_some() {
        class.push_str(" matrix-thin");
    }
    if c.total {
        class.push_str(" matrix-total");
    }
    let content = match c.record {
        None => view! { "—" }.into_any(),
        Some(record) => {
            let rate = c.rate.map(|(text, tone)| {
                view! {
                    " "
                    <span class=format!("matrix-rate {tone}")>{text}</span>
                }
            });
            let thin = c.thin.map(|text| {
                view! {
                    " "
                    <span class="shape pre sample">{text}</span>
                }
            });
            view! {
                <span>{record}</span>
                {rate}
                {thin}
            }
            .into_any()
        }
    };
    view! {
        <td class=class data-tip=c.tip.clone() title=c.tip>
            {content}
        </td>
    }
}

fn row_view(r: RowModel) -> impl IntoView {
    let klass = r.klass.map(|k| {
        view! {
            " "
            <span class="hint matrix-klass">{k}</span>
        }
    });
    let mark = r.noted.then(|| {
        view! {
            " "
            <span class="shape pre unknown matrix-note-mark"></span>
        }
    });
    let tip = (!r.tip.is_empty()).then_some(r.tip);
    let cells = r
        .cells
        .into_iter()
        .map(cell_view)
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <tr class=r.unknown.then_some("matrix-unknown")>
            <td data-tip=tip.clone() title=tip>
                <span>{r.label}</span>
                {klass}
                {mark}
            </td>
            {cells}
        </tr>
    }
}

fn head_view(m: &TableModel) -> impl IntoView {
    let decks = m
        .decks
        .iter()
        .map(|(label, tip)| {
            view! {
                <th class="num" data-tip=tip.clone() title=tip.clone()>
                    {label.clone()}
                </th>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <tr>
            <th>{m.first.clone()}</th>
            {decks}
            <th class="num">{m.total.clone()}</th>
        </tr>
    }
}

/// 原型对阵卡（index.html `#matches-archetype-matrix` 1:1）。
#[component]
pub(crate) fn ArchetypeMatrixCard() -> AnyView {
    let reveal_library = REVEAL_LIBRARY.with(|flag| flag.replace(false));
    let ctx = use_app();
    let tr = ctx.tr;
    let mc = expect_context::<MatchesCtx>();
    // 接页外底账：在途时切走再切回，回包晚到也落在这一页上（R14-X1）
    let st = MatrixStore::kept();
    let env = Env {
        tr,
        mc,
        refresh_busy: RwSignal::new(false),
        revert_busy: RwSignal::new(false),
    };

    // 筛选 / 范围 / 战绩版本变化即重拉；同一轮里连改几个信号只跑一次。三个信号每轮都读（订阅），拉不拉由
    // [`matrix_due`] 对照 TS 判（N-1：首页成功之前只在改筛选时拉；重挂进页不重拉）
    Effect::new(move |_| {
        let now = MatrixKey {
            rev: mc.rev.get(),
            filter: mc.query.get(),
            include_archived: mc.include_archived.get(),
        };
        let (filter, include_archived) = (now.filter.clone(), now.include_archived);
        if MEMORY.with_borrow_mut(|m| matrix_due(&mut m.synced, now)) {
            spawn_local(refetch(filter, include_archived));
        }
    });

    let table = Memo::new(move |_| {
        st.data
            .with(|d| d.as_deref().and_then(|d| table_model(tr, d)))
    });
    // IR2-E-23：只有战棋局时整卡收起（宿主 `shareCard.bgOnly`；旧宿主没给分享图投影时看 `bgOnlyMetrics`）
    let bg_only = move || {
        mc.summary.with(|s| {
            s.as_ref().is_some_and(|s| {
                s.share_card
                    .as_ref()
                    .map_or(s.bg_only_metrics.is_some(), |c| c.bg_only)
            })
        })
    };
    // 热帧每帧都换整帧：按值比较，只在开关真变了时通知按钮
    let cloud_on = Memo::new(move |_| {
        ctx.state
            .with(|s| s.as_ref().is_some_and(|s| s.settings.cloud_stats_enabled))
    });
    let refresh_tip = move || {
        tr.get(if cloud_on.get() {
            "matrix.refreshTip"
        } else {
            "matrix.refreshNeedsCloud"
        })
    };
    let revert_hidden = move || {
        st.data.with(|d| {
            d.as_ref()
                .and_then(|d| d.library.as_ref())
                .is_none_or(|l| l.origin != ArchetypeOrigin::Refreshed)
        })
    };
    let no_data = move || st.data.with(Option::is_none);
    let source = move || {
        st.data.with(|d| {
            d.as_ref()
                .map(|d| library_text(tr, d.library.as_ref()))
                .unwrap_or_default()
        })
    };
    let has = move || table.with(Option::is_some);
    let head = move || table.with(|m| m.as_ref().map(head_view));
    let rows = move || {
        table.get().map(|m| {
            m.rows
                .into_iter()
                .map(row_view)
                .map(IntoAny::into_any)
                .collect_view()
        })
    };
    let summary = move || {
        table
            .with(|m| m.as_ref().map(|m| m.summary.clone()))
            .unwrap_or_default()
    };

    view! {
        <div
            id="matches-archetype-matrix"
            class="card stats-card archetype-matrix col-12"
            class:hidden=move || bg_only() && !reveal_library
        >
            <div class="card-tools">
                <h2 data-i18n="matrix.title">{tr.t("matrix.title")}</h2>
                <button
                    type="button"
                    id="btn-archetypes-refresh"
                    class="btn ghost"
                    class:is-loading=move || env.refresh_busy.get()
                    disabled=move || env.refresh_busy.get() || !cloud_on.get()
                    data-tip=refresh_tip
                    title=refresh_tip
                    on:click=move |_| start_refresh(env)
                >
                    {icon("i-refresh", "ic")}
                    <span data-i18n="matrix.refresh">{tr.t("matrix.refresh")}</span>
                </button>
                <button
                    type="button"
                    id="btn-archetypes-revert"
                    class="btn ghost"
                    class:hidden=revert_hidden
                    class:is-loading=move || env.revert_busy.get()
                    disabled=move || env.revert_busy.get()
                    on:click=move |_| start_revert(env)
                >
                    {icon("i-reset", "ic")}
                    <span data-i18n="matrix.revert">{tr.t("matrix.revert")}</span>
                </button>
            </div>
            <p class="hint" data-i18n="matrix.hint">{tr.t("matrix.hint")}</p>
            <p id="matrix-source" class="hint">{source}</p>
            <div class="table-wrap">
                <div class="table-scroll table-scroll-x">
                    <table id="matrix-table" class="table matrix-table" class:hidden=move || !has()>
                        <thead id="matrix-head">{head}</thead>
                        <tbody id="matrix-body">{rows}</tbody>
                    </table>
                </div>
            </div>
            <p id="matrix-summary" class="hint">{summary}</p>
            // 还没拉到（null）时两样都不出；拉到了但范围里没有构筑对战才出空态
            <p
                id="matrix-empty"
                class="hint"
                class:hidden=move || has() || no_data()
                data-i18n="matrix.empty"
            >
                {tr.t("matrix.empty")}
            </p>
            // 首拉未返回 / 失败（IR2-E-28）：骨架与错误态 +「重试」
            <div
                id="matrix-loading"
                class="skel-row"
                class:hidden=move || !(no_data() && st.loading.get())
                aria-hidden="true"
            ></div>
            <p
                id="matrix-error"
                class="form-msg err"
                class:hidden=move || !(no_data() && !st.loading.get() && st.failed.get())
            >
                {icon("i-err-f", "ic")}
                <span data-i18n="matrix.loadFailed">{tr.t("matrix.loadFailed")}</span>
                <button
                    type="button"
                    id="btn-matrix-retry"
                    class="btn ghost"
                    on:click=move |_| spawn_local(refetch_current(env))
                >
                    {icon("i-refresh", "ic")}
                    <span data-i18n="act.retry">{tr.t("act.retry")}</span>
                </button>
            </p>
        </div>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    /// 文案取键名本身（同 TS 用例的 Proxy 写法）：断言只认「用的是哪个键」。
    fn tr_keys() -> Tr {
        Tr::default()
    }

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn bucket(w: i64, l: i64) -> MatchSummaryBucket {
        MatchSummaryBucket {
            w,
            l,
            tied: 0,
            total: w + l,
        }
    }

    /// rendererArchetypeMatrix.test.ts 的 `MATRIX`（按线上 JSON 读回），加上宿主会给的格投影与阈值（r10；口径用例在
    /// hm-data `archetypes::matrix::cell_views_match_ts_fill_bucket_cell`）。
    fn matrix_wire() -> serde_json::Value {
        serde_json::json!({
            "decks": [
                { "key": "fp-a", "name": "我的法", "klass": "MAGE", "games": 9 },
                { "key": "*", "games": 2, "other": true }
            ],
            "rows": [
                {
                    "id": "druid-attack", "name": "攻击德", "klass": "DRUID",
                    "total": { "w": 5, "l": 3, "tied": 0, "total": 8 },
                    "cells": [{ "w": 5, "l": 2, "tied": 0, "total": 7 }, { "w": 0, "l": 1, "tied": 0, "total": 1 }],
                    "backfilled": 2, "ambiguous": 0,
                    "cellViews": [
                        { "rate": 71, "rateTone": "wr-high", "thin": false },
                        { "rate": 0, "rateTone": "wr-low", "thin": true }
                    ],
                    "totalView": { "rate": 63, "rateTone": "wr-high", "thin": false }
                },
                {
                    "id": "", "name": "",
                    "total": { "w": 1, "l": 2, "tied": 0, "total": 3 },
                    "cells": [{ "w": 1, "l": 1, "tied": 0, "total": 2 }],
                    "backfilled": 0, "ambiguous": 0,
                    "cellViews": [{ "rate": 50, "rateTone": "wr-mid", "thin": true }],
                    "totalView": { "rate": 33, "rateTone": "wr-low", "thin": true }
                }
            ],
            "total": 11, "identified": 8, "backfilled": 2, "scope": "active",
            "library": { "origin": "refreshed", "count": 30, "patch": "36.6" },
            "thinMin": 5
        })
    }

    fn matrix() -> ArchetypeMatrix {
        let wire = matrix_wire();
        let decoded = crate::tree_de::archetype_matrix(&wire).expect("生产读取器解矩阵样例");
        assert_eq!(
            decoded,
            serde_json::from_value(wire).expect("契约解矩阵样例")
        );
        decoded
    }

    #[test]
    fn matrix_reader_preserves_sources_alignment_counts_and_reply_priority() {
        use crate::bridge::ipc_reply_from_tree_with;
        use crate::tree_de::archetype_matrix;
        use crate::value_de::parity::check_tree_with;
        use serde::Deserialize;
        use serde_json::json;

        for scope in ["active", "all"] {
            for origin in ["none", "bundled", "user", "refreshed"] {
                let mut wire = matrix_wire();
                wire["scope"] = json!(scope);
                wire["library"]["origin"] = json!(origin);
                wire["library"]["count"] = json!(i64::MAX);
                wire["rows"][0]["ambiguous"] = json!(i64::MAX);
                wire["rows"][0]["total"]["tied"] = json!(i64::MIN);
                let decoded = archetype_matrix(&wire).unwrap();
                assert_eq!(decoded.decks[0].key, "fp-a");
                assert_eq!(decoded.decks[1].other, Some(true));
                assert_eq!(decoded.rows[0].cells.len(), 2);
                assert_eq!(
                    decoded.rows[1].cells.len(),
                    1,
                    "保留缺格，交给既有模型补空态"
                );
                assert_eq!(decoded.rows[0].ambiguous, i64::MAX);
                assert_eq!(decoded.rows[0].total.tied, i64::MIN);
                check_tree_with(wire.clone(), archetype_matrix);

                // 同时符合失败信封时仍先认完整数据；数据破损才回退到失败信封。
                wire["ok"] = json!(false);
                wire["error"] = json!("forbidden");
                assert_eq!(
                    ipc_reply_from_tree_with(&wire, archetype_matrix),
                    Ok(IpcReply::Data(decoded))
                );
                wire["rows"][0]["total"]["w"] = json!(null);
                let rejected = ipc_reply_from_tree_with(&wire, archetype_matrix);
                assert!(matches!(rejected, Ok(IpcReply::Failed(_))));
                assert_eq!(
                    rejected.map_err(str::to_owned),
                    IpcReply::<ArchetypeMatrix>::deserialize(&wire).map_err(|e| e.to_string())
                );
            }
        }
    }

    #[test]
    fn table_follows_host_rows_and_marks_unknown_and_thin_cells() {
        let tr = tr_keys();
        let m = table_model(tr, &matrix()).expect("有构筑对战");
        assert_eq!(m.first, "matrix.colArchetype");
        assert_eq!(
            m.decks.iter().map(|(l, _)| l.as_str()).collect::<Vec<_>>(),
            ["我的法", "matrix.otherDecks"]
        );
        assert_eq!(m.decks[0].1, "我的法 · matrix.deckGames");
        assert_eq!(m.total, "matrix.colTotal");
        assert_eq!(m.rows.len(), 2);
        let first = &m.rows[0];
        assert_eq!(first.label, "攻击德");
        assert_eq!(first.klass.as_deref(), Some("DRUID"), "缺译回原文");
        assert!(
            first.noted && first.tip.contains("matrix.rowBackfilled"),
            "回填局数写进提示"
        );
        assert_eq!(first.cells.len(), 3, "两列卡组 + 合计");
        assert_eq!(first.cells[0].record.as_deref(), Some("5-2"));
        assert_eq!(
            first.cells[0].rate,
            Some(("71%".to_owned(), "wr-high".to_owned())),
            "胜率与色阶读宿主 cellViews"
        );
        assert_eq!(first.cells[0].thin, None, "7 局不叠样本标记");
        assert_eq!(
            first.cells[1].thin.as_deref(),
            Some("state.sampleN"),
            "1 局叠 ○"
        );
        assert!(first.cells[2].total);
        let unknown = &m.rows[1];
        assert!(unknown.unknown);
        assert_eq!(unknown.label, "matrix.unknownRow");
        assert!(unknown.tip.ends_with("matrix.unknownTip"));
        assert_eq!(
            unknown.cells[1],
            CellModel {
                record: None,
                rate: None,
                thin: None,
                tip: None,
                total: false
            },
            "宿主少给的格按空桶补（写「—」，不挂说明）"
        );
        assert_eq!(m.summary, "matrix.summary");
        let empty = ArchetypeMatrix {
            total: 0,
            ..matrix()
        };
        assert_eq!(table_model(tr, &empty), None, "范围里没有构筑对战出空态");
    }

    #[test]
    fn cells_write_ties_and_thin_tips() {
        let tr = tr_with(&[
            ("state.sampleN", "样本 {n}"),
            ("matrix.thinTip", "少于 {min} 局，仅供参考"),
            (
                "matrix.cellTip",
                "{deck} 对 {arch}：{w} 胜 {l} 负（胜率 {rate}%）",
            ),
        ]);
        let tied = MatchSummaryBucket {
            w: 0,
            l: 0,
            tied: 2,
            total: 2,
        };
        // 宿主投影：只有平局 → 没有胜率、2 局样本少；2-3 → 40% 低、5 局不算样本少
        let tied_view = ArchetypeCellVM {
            rate: None,
            rate_tone: None,
            thin: true,
        };
        let tip = cell_tip(tr, "甲", "乙", &tied, tied_view.rate);
        assert_eq!(tip, "甲 对 乙：0 胜 0 负（胜率 —%）");
        let c = cell_model(tr, &tied, Some(&tied_view), tip, false, 5);
        assert_eq!(c.record.as_deref(), Some("0-0-2"));
        assert_eq!(c.rate, None, "没有分出胜负不写胜率");
        assert_eq!(c.thin.as_deref(), Some("样本 2"));
        assert_eq!(
            c.tip.as_deref(),
            Some("甲 对 乙：0 胜 0 负（胜率 —%）\n少于 5 局，仅供参考"),
            "阈值读宿主 thinMin"
        );
        let full_view = ArchetypeCellVM {
            rate: Some(40),
            rate_tone: Some(hm_contract::types::WrTone::Low),
            thin: false,
        };
        let full = cell_model(tr, &bucket(2, 3), Some(&full_view), String::new(), true, 5);
        assert_eq!(full.rate, Some(("40%".to_owned(), "wr-low".to_owned())));
        assert_eq!(full.thin, None, "5 局不算样本少");
        let legacy = cell_model(tr, &bucket(2, 3), None, String::new(), false, 0);
        assert_eq!(
            (legacy.rate, legacy.thin),
            (None, None),
            "旧宿主没给投影：只写 W-L"
        );
    }

    #[test]
    fn labels_and_library_source() {
        let tr = tr_keys();
        let deck = |v: serde_json::Value| -> ArchetypeMatrixDeck {
            serde_json::from_value(v).expect("列样例")
        };
        assert_eq!(
            deck_label(
                tr,
                &deck(serde_json::json!({ "key": "k", "games": 1, "klass": "MAGE" }))
            ),
            "MAGE"
        );
        assert_eq!(
            deck_label(tr, &deck(serde_json::json!({ "key": "", "games": 1 }))),
            "matrix.noDeck"
        );
        let lib = |origin: ArchetypeOrigin, count: i64| ArchetypeLibraryInfo {
            origin,
            count,
            patch: None,
        };
        assert_eq!(library_text(tr, None), "matrix.library.none");
        assert_eq!(
            library_text(tr, Some(&lib(ArchetypeOrigin::Bundled, 0))),
            "matrix.library.none",
            "空库"
        );
        assert_eq!(
            library_text(tr, Some(&lib(ArchetypeOrigin::User, 3))),
            "matrix.library.user"
        );
        let tr = tr_with(&[("matrix.library.bundled", "随包（补丁 {patch}，{n} 个）")]);
        assert_eq!(
            library_text(tr, Some(&lib(ArchetypeOrigin::Bundled, 30))),
            "随包（补丁 —，30 个）"
        );
    }

    #[test]
    fn refresh_errors_and_draft_summary() {
        let d = I18n::new(
            "zh-CN".to_owned(),
            [
                ("matrix.err.stale", "草稿已经变了"),
                ("matrix.err.generic", "操作失败：{code}"),
                (
                    "matrix.draft.summary",
                    "现有 {local}；云端 {cloud}：新增 {added}，未收录 {skipped}",
                ),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        );
        assert_eq!(refresh_error_text(&d, "stale"), "草稿已经变了");
        assert_eq!(refresh_error_text(&d, "forbidden"), "操作失败：forbidden");
        let failed = ArchetypeRefreshReply::failed("noDraft");
        assert_eq!(reply_error(&failed), Some("noDraft"));
        let report: ArchetypeRefreshReport = serde_json::from_value(serde_json::json!({
            "ok": true, "draftId": "0123abcd", "generatedAt": 1, "source": "Firestone",
            "slice": { "format": "standard", "rank": "legend", "time": "last-patch" },
            "localCount": 28, "cloudCount": 24,
            "report": { "likelyStale": [], "missingLocally": [], "unknownCoreCards": [] },
            "additions": [], "skipped": [{ "cloudId": 3, "name": "mixed", "totalGames": 10.0, "reason": "class" }],
            "detailFailures": []
        }))
        .expect("草稿样例");
        assert_eq!(
            draft_summary(&d, &report),
            "现有 28；云端 24：新增 0，未收录 1"
        );
        assert_eq!(
            reply_error(&ArchetypeRefreshReply::Report(report)),
            None,
            "报告不是失败"
        );
    }

    /// rendererArchetypeMatrix.test.ts ③：草稿报告正文含来源 / 摘要 / 新增 / 疑似过期 / 未收录（TS `buildDraftBody`）；
    /// 补丁变了才写补丁行，空小节整节不出，最后是确认说明。
    #[test]
    fn draft_report_blocks_follow_build_draft_body() {
        let d = I18n::new(
            "zh-CN".to_owned(),
            [
                ("matrix.draft.patch", "{from} → {to}"),
                (
                    "matrix.draft.addedItem",
                    "{name}（{klass}，{games} 局）：{cards}",
                ),
                ("matrix.draft.staleItem", "{id}（{name}）"),
                ("matrix.draft.skippedItem", "{name} · {games} · {reason}"),
                ("matrix.draft.skip.class", "职业不明"),
                ("class.HUNTER", "猎人"),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        );
        // TS 用例的 `REPORT`
        let mut report: ArchetypeRefreshReport = serde_json::from_value(serde_json::json!({
            "ok": true, "draftId": "0123abcd0123abcd", "generatedAt": 1, "source": "Firestone",
            "slice": { "format": "standard", "rank": "legend-diamond", "time": "last-patch" },
            "basePatch": "36.6", "upstreamPatch": "36.8", "localCount": 28, "cloudCount": 24,
            "report": {
                "likelyStale": [{ "id": "mage-old", "nameEn": "Old Mage" }],
                "missingLocally": [], "unknownCoreCards": []
            },
            "additions": [{
                "id": "face-hunter-cloud2", "cloudId": 2, "klass": "HUNTER", "name": "Face Hunter",
                "coreCards": [{ "id": "H1", "name": "猎1", "perGame": 1.8 }, { "id": "H2", "perGame": 1.2 }],
                "totalGames": 799.6
            }],
            "skipped": [{ "cloudId": 3, "name": "mixed", "totalGames": 10.0, "reason": "class" }],
            "detailFailures": []
        }))
        .expect("草稿样例");
        let para = |text: &str, hint: bool| DraftBlock::Para {
            text: text.to_owned(),
            hint,
        };
        let list = |title: &str, item: &str| DraftBlock::List {
            title: title.to_owned(),
            items: vec![item.to_owned()],
        };
        assert_eq!(
            draft_blocks(&d, &report),
            vec![
                para("matrix.draft.source", true),
                para("matrix.draft.summary", false),
                para("36.6 → 36.8", false),
                list(
                    "matrix.draft.added",
                    "Face Hunter（猎人，800 局）：猎1 / H2"
                ),
                list("matrix.draft.stale", "mage-old（Old Mage）"),
                list("matrix.draft.skipped", "mixed · 10 · 职业不明"),
                para("matrix.draft.confirmNote", true),
            ]
        );
        // 补丁没变不写补丁行；没有新增写「无新增」；查不到的核心卡与明细失败各出一块
        report.upstream_patch = Some("36.6".to_owned());
        report.additions.clear();
        report.report.likely_stale[0].name_en = None;
        report.report.unknown_core_cards = vec![hm_contract::ipc::UnknownCoreCard {
            archetype_id: "druid-ramp".to_owned(),
            card_id: "X9".to_owned(),
        }];
        report.detail_failures = vec![7, 8];
        let blocks = draft_blocks(&d, &report);
        assert_eq!(blocks[2], para("matrix.draft.noAdditions", false));
        assert_eq!(
            blocks[3],
            list("matrix.draft.stale", "mage-old"),
            "无英文名只写 id"
        );
        assert_eq!(
            blocks[5],
            list("matrix.draft.unknownCards", "druid-ramp: X9")
        );
        assert_eq!(blocks[6], para("matrix.draft.failures", true));
        assert_eq!(blocks.len(), 8);
    }

    #[test]
    fn matrix_query_flattens_the_ten_filters() {
        let filter = MatchQuery {
            opp_class: "MAGE".to_owned(),
            ..MatchQuery::default()
        };
        let args = MatrixArgs {
            query: MatrixQuery {
                filter: &filter,
                include_archived: true,
            },
        };
        let v = serde_json::to_value(&args).expect("可序列化");
        assert_eq!(v["query"]["oppClass"], "MAGE");
        assert_eq!(v["query"]["includeArchived"], true);
        assert_eq!(
            v["query"]["gameType"], "",
            "十项筛选恒在（同 TS matchFilterQuery）"
        );
    }

    fn key(rev: u64, month: &str, include_archived: bool) -> MatrixKey {
        MatrixKey {
            rev,
            filter: MatchQuery {
                month: month.to_owned(),
                ..MatchQuery::default()
            },
            include_archived,
        }
    }

    /// N-1 残余分支（NEW-r12-mainstate-03）：首页首拉失败 / 在途（`rev` 一直是 0）时，TS 改筛选照样拉矩阵
    /// （`appMatches.ts:753` 不看首页成过没有）；首次挂载本身不拉，等首页成功（`:707`）。
    #[test]
    fn filter_change_fetches_the_matrix_before_any_first_page_success() {
        let mut synced = None;
        assert!(
            !matrix_due(&mut synced, key(0, "", false)),
            "首次挂载、首页未成功：不拉"
        );
        assert!(
            matrix_due(&mut synced, key(0, "2026-10", false)),
            "首页还没成功过也照拉（改筛选）"
        );
        assert!(
            matrix_due(&mut synced, key(0, "2026-10", true)),
            "改统计范围同改筛选"
        );
        assert!(
            !matrix_due(&mut synced, key(0, "2026-10", true)),
            "什么都没变：不拉"
        );
        assert!(
            matrix_due(&mut synced, key(1, "2026-10", true)),
            "首页成功（rev 自增）：拉"
        );
    }

    /// 进页即重拉的预存差异：TS 切页不重建 DOM、不拉；WASM 重挂时三项与上次对齐的相同就不拉。切走期间首页又成功过
    /// （在途请求切页后才到 / 回页补拉）时 `rev` 不同，照拉。
    #[test]
    fn remount_with_nothing_changed_does_not_refetch() {
        let mut synced = None;
        assert!(!matrix_due(&mut synced, key(0, "", false)));
        assert!(matrix_due(&mut synced, key(1, "", false)), "首页成功");
        // 切走再切回：Effect 首跑，三项同上次
        assert!(!matrix_due(&mut synced, key(1, "", false)), "重挂不重拉");
        // 切走期间首页刷新成功
        assert!(
            matrix_due(&mut synced, key(2, "", false)),
            "回页时 rev 已涨：拉"
        );
        // 改回此前用过的筛选也算变化（TS 每次改筛选都拉）
        assert!(matrix_due(&mut synced, key(2, "2026-09", false)));
        assert!(matrix_due(&mut synced, key(2, "", false)));
    }

    /// 理论上首挂时首页已成功过（底账 `rev > 0`、本页从没挂过矩阵卡）：照 TS 首页成功即拉。
    #[test]
    fn first_mount_after_a_first_page_success_fetches() {
        let mut synced = None;
        assert!(matrix_due(&mut synced, key(3, "", false)));
        assert_eq!(synced, Some(key(3, "", false)), "基准记成本轮");
    }

    /// 挂一次矩阵卡 = 一个页面 Owner；`cleanup` = 切走（页内句柄随之销毁，底账留着）。
    fn mount() -> (Owner, MatrixStore) {
        let page = Owner::new();
        let st = page.with(MatrixStore::kept);
        (page, st)
    }

    fn reset_ledger() {
        DATA.with(|s| s.set(None));
        LOADING.with(|s| s.set(false));
        FAILED.with(|s| s.set(false));
    }

    /// R14-X1：手上没有矩阵时在途切走、回包到达前切回——回包落到新挂的这一页，骨架收起。此前挂载时把底账复制进页内
    /// 信号，回包只写进底账与旧页已释放的信号，新页停在骨架（TS 的 DOM 常驻，回包随时落到卡上）。
    #[test]
    fn reply_landing_after_remount_reaches_the_new_page() {
        reset_ledger();
        let (page, _) = mount();
        let seq = begin_fetch();
        page.cleanup();
        let (back, st) = mount();
        assert!(
            st.loading.get_untracked() && st.data.get_untracked().is_none(),
            "切回时仍在途：骨架"
        );
        assert!(settle_fetch(seq, Some(Arc::new(matrix()))), "回包落账");
        assert_eq!(
            st.data.get_untracked().as_deref(),
            Some(&matrix()),
            "新页拿到回包"
        );
        assert_eq!(
            (st.loading.get_untracked(), st.failed.get_untracked()),
            (false, false),
            "骨架与错误态都收起"
        );
        back.cleanup();
        reset_ledger();
    }

    /// R14-X1 之二：已有上一份矩阵时改筛选、在途切走再切回——切回先照旧显示上一份（不闪骨架），回包一到即换成新筛选的
    /// 结果。此前停在上一次的筛选，直到再换筛选、首页成功或再切一次页。
    #[test]
    fn remounted_page_with_an_old_matrix_shows_the_new_filter_reply() {
        reset_ledger();
        let old = Arc::new(matrix());
        let (page, _) = mount();
        assert!(
            settle_fetch(begin_fetch(), Some(Arc::clone(&old))),
            "筛选 A 的矩阵"
        );
        let seq = begin_fetch();
        page.cleanup();
        let (back, st) = mount();
        assert_eq!(st.data.get_untracked(), Some(old), "切回先显示上一份");
        assert!(st.loading.get_untracked(), "筛选 B 仍在途");
        let fresh = ArchetypeMatrix {
            total: 3,
            identified: 1,
            ..matrix()
        };
        assert!(settle_fetch(seq, Some(Arc::new(fresh.clone()))));
        assert_eq!(
            st.data.get_untracked().as_deref(),
            Some(&fresh),
            "换成筛选 B 的结果"
        );
        assert_eq!(
            (st.loading.get_untracked(), st.failed.get_untracked()),
            (false, false)
        );
        back.cleanup();
        reset_ledger();
    }

    /// 序号丢弃乱序到达的旧回包；失败保留上一份、只亮失败位（同 TS `mx.failed`）。
    #[test]
    fn stale_replies_are_dropped_and_failures_keep_the_last_matrix() {
        reset_ledger();
        let (page, st) = mount();
        let first = begin_fetch();
        let second = begin_fetch();
        assert!(
            !settle_fetch(first, Some(Arc::new(matrix()))),
            "被取代的回包不落账"
        );
        assert!(st.data.get_untracked().is_none() && st.loading.get_untracked());
        assert!(settle_fetch(second, Some(Arc::new(matrix()))));
        assert!(settle_fetch(begin_fetch(), None), "这一次失败");
        assert!(
            st.data.get_untracked().is_some()
                && st.failed.get_untracked()
                && !st.loading.get_untracked(),
            "失败保留上一份"
        );
        page.cleanup();
        reset_ledger();
    }
}
