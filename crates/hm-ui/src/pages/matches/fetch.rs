//! 数据拉取（对照 `appMatches.ts` 的 `maybeRefetchMatches` / `bumpMatchFilters` / `scheduleMatchesRetry` /
//! `refetchMatchesIfStale`、`appMatches/filters.ts` 的 `refreshMatchSummary`、`paging.ts` 的「加载更早」、
//! `archiveOverview.ts` 的 `refreshArchiveSummary`）。
//!
//! 口径照 TS：分页请求按（理由|主播模式|筛选键）去重、同（主播模式|筛选键）在途时非强制调用跳过（R-26）；
//! 序号丢弃乱序旧响应；版本号刷新在同一范围内合并保住已翻出的更早页（D1-17）；失败退避 1 s 起翻倍、
//! 封顶 30 s；本页不可见（别的页签 / 主窗藏进托盘）时版本号与终局刷新只标脏，切回再拉（IR2-H-05）。
//! 摘要按筛选键去重与退避，失败时保留同键旧摘要（IR2-A-01）。
//!
//! 与 TS 的差异：TS 在应用启动时就拉首页（不论在哪个页签）；WASM 主窗只在本页挂载后才拉——本页不在时
//! 没有组件订阅帧，`matchesRevision` 的变化由进页时与 [`Book::seen_rev`] 对比补上。

use std::sync::Arc;
use std::time::Duration;

use hm_contract::ipc::{ArchiveSummaryReply, IpcReply, MatchPageReply};
use hm_contract::types::MatchSummary;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;

use super::store::{
    self, book, next_delay, row_key, sto, Book, IoKind, Row, DISPLAY_STEP, PAGE_SIZE, RETRY_BASE_MS,
};
use super::MatchQuery;
use crate::app::{AppCtx, MainState, Tab};
use crate::bridge::{self, BridgeError};
use crate::feedback::{toast, ToastKind};
use crate::i18n::Tr;
use crate::tree_de;

/* ───────────────────────── 请求形状（TS `IPC_ARG_NAMES`） ───────────────────────── */

/// `{ query: … }`（`get-match-page` / `get-match-summary` 的具名参数）。
#[derive(Serialize)]
struct QueryArgs<T> {
    query: T,
}

/// 摘要查询：十键筛选 + 统计范围（TS `{ ...matchFilterQuery(), includeArchived }`）。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FilterQuery<'a> {
    #[serde(flatten)]
    filter: &'a MatchQuery,
    include_archived: bool,
}

/// 分页查询：偏移 / 条数 / 游标（R-28）+ 筛选 + 统计范围。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageQuery<'a> {
    offset: usize,
    limit: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<&'a str>,
    #[serde(flatten)]
    filter: &'a MatchQuery,
    include_archived: bool,
}

/// 拆宿主信封：失败信封（越权 `forbidden` 等）按宿主拒绝处理，错误码进 [`BridgeError::Rejected`]。
pub(super) fn reply<T>(res: Result<IpcReply<T>, BridgeError>) -> Result<T, BridgeError> {
    match res? {
        IpcReply::Data(data) => Ok(data),
        IpcReply::Failed(envelope) => {
            Err(BridgeError::Rejected(envelope.error.unwrap_or_default()))
        }
    }
}

/* ───────────────────────── 帧切片与可见性 ───────────────────────── */

/// 帧里与战绩拉取有关的几位。
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct FetchFrame {
    pub(super) ready: bool,
    pub(super) streamer: bool,
    /// `game.result`（终局边沿触发刷新）
    pub(super) result: String,
    pub(super) revision: i64,
}

impl FetchFrame {
    pub(super) fn of(state: Option<&MainState>) -> Self {
        state.map_or_else(Self::default, |s| Self {
            ready: true,
            streamer: s.settings.streamer_mode,
            result: s.game.result.clone().unwrap_or_default(),
            revision: s.matches_revision,
        })
    }

    fn now(ctx: AppCtx) -> Self {
        ctx.state.with_untracked(|s| Self::of(s.as_deref()))
    }
}

fn doc_hidden() -> bool {
    web_sys::window()
        .and_then(|w| w.document())
        .is_some_and(|d| d.hidden())
}

/// 本页此刻是否可见（页签激活且主窗未隐藏，TS `matchesVisible`）。
fn page_visible(ctx: AppCtx) -> bool {
    ctx.tab.with_untracked(|t| t.page() == Tab::Matches) && !doc_hidden()
}

/* ───────────────────────── 分页首页 ───────────────────────── */

/// 一次首页请求的计划（`maybeRefetchMatches` 判定通过后的产物）。
#[derive(Debug, PartialEq)]
struct FetchPlan {
    seq: u64,
    streamer: bool,
    filter_key: String,
    flight_key: String,
    /// 切入主播模式而缓存不是脱敏的：发请求前先清空（隐私边界）
    clear: bool,
}

impl Book {
    /// `maybeRefetchMatches` 的判定部分（纯记账，原生可测）。
    fn plan_fetch(
        &mut self,
        f: &FetchFrame,
        force: bool,
        visible: bool,
        filter_key: &str,
    ) -> Option<FetchPlan> {
        let entered_terminal = !f.result.is_empty() && f.result != self.last_result;
        self.last_result.clone_from(&f.result);
        let mode_changed = self.last_streamer != Some(f.streamer);
        self.last_streamer = Some(f.streamer);
        // 初始一次、主播模式切换一次、每局首次进入终局一次
        if !force && self.loaded && !mode_changed && !entered_terminal {
            return None;
        }
        // 不可见时版本号与终局刷新只标脏；首拉与隐私边界照常（IR2-H-05）
        if self.loaded && !mode_changed && !visible {
            self.stale = true;
            return None;
        }
        self.stale = false;
        let reason = if force {
            format!("force:{}", f.revision)
        } else if !self.loaded {
            "initial".to_owned()
        } else if mode_changed {
            "privacy".to_owned()
        } else {
            format!("result:{}", f.result)
        };
        let streamer_bit = u8::from(f.streamer);
        let key = format!("{reason}|{streamer_bit}|{filter_key}");
        if key == self.key {
            return None;
        }
        let flight_key = format!("{streamer_bit}|{filter_key}");
        if !force && self.in_flight.as_deref() == Some(flight_key.as_str()) {
            return None;
        }
        self.key = key;
        self.fetch_seq += 1;
        self.in_flight = Some(flight_key.clone());
        Some(FetchPlan {
            seq: self.fetch_seq,
            streamer: f.streamer,
            filter_key: filter_key.to_owned(),
            flight_key,
            clear: f.streamer && self.cache_streamer != Some(true),
        })
    }

    /// 摘要请求占键：同键在途则跳过，否则返回本次序号（`beginMatchSummaryReq`）。
    fn begin_summary(&mut self, key: &str) -> Option<u64> {
        if self.summary_in_flight.as_deref() == Some(key) {
            return None;
        }
        self.summary_seq += 1;
        self.summary_in_flight = Some(key.to_owned());
        Some(self.summary_seq)
    }

    /// 只有当前序号的请求能清在途键（`settleMatchSummaryReq`）。
    fn settle_summary(&mut self, seq: u64) {
        if seq == self.summary_seq {
            self.summary_in_flight = None;
        }
    }

    /// 记下一次（已被接受的）摘要失败；返回是不是这个键的首次失败（只在首次落日志，退避重试期间不刷屏）。
    fn note_summary_failure(&mut self, key: &str) -> bool {
        let first = self.summary_failed_key != key;
        if first {
            self.summary_failed_key = key.to_owned();
        }
        first
    }
}

/// 当前筛选键是不是「摘要失败、正在退避重试」（TS `matchSummaryFailed`：失败键非空且等于当前键）。按键现算——
/// 切回失败过的键立刻写「统计暂不可用」，再失败也不会停在「加载中」（NEW-hmui-b2-03：此前 `bump` 把失败信号
/// 清成假、却留着失败键，「失败键 A → 改到 B（在途）→ 改回 A 再失败」时信号不再置真）。
fn summary_failed_for(failed_key: &str, key: &str) -> bool {
    !failed_key.is_empty() && failed_key == key
}

/// 页面挂载时装上：帧驱动的刷新、主窗重新可见时补拉（TS `app.ts` 的 `onState` / `renderMainWindow` /
/// `visibilitychange` 三处调用）。
pub(super) fn install(ctx: AppCtx) {
    let frame = Memo::new(move |_| ctx.state.with(|s| FetchFrame::of(s.as_deref())));
    Effect::new(move |prev: Option<bool>| {
        let f = frame.get();
        if !f.ready {
            return prev.unwrap_or(false);
        }
        on_frame(ctx, &f, prev != Some(true));
        true
    });
    let visibility = window_event_listener_untyped("visibilitychange", move |_| {
        if !doc_hidden() && book(|b| b.stale) {
            maybe_refetch(ctx, true);
        }
    });
    on_cleanup(move || visibility.remove());
}

/// 一帧到达：版本号变了强制重拉；进页时有攒下的刷新（不在本页期间版本号涨过 / 标过脏）也强制。
fn on_frame(ctx: AppCtx, f: &FetchFrame, first: bool) {
    let force = book(|b| {
        let changed = b.seen_rev.is_some_and(|r| r != f.revision);
        b.seen_rev = Some(f.revision);
        changed || (first && b.stale)
    });
    maybe_refetch(ctx, force);
}

/// `maybeRefetchMatches(force)`。
pub(super) fn maybe_refetch(ctx: AppCtx, force: bool) {
    let f = FetchFrame::now(ctx);
    if !f.ready {
        return;
    }
    let visible = page_visible(ctx);
    let (q, archived) = store::current_query();
    let filter_key = store::filter_key(&q, archived);
    let Some(plan) = book(|b| b.plan_fetch(&f, force, visible, &filter_key)) else {
        return;
    };
    if plan.clear {
        // 隐私边界优先：切入主播模式后，在脱敏回包到达前绝不保留旧的真实 BattleTag
        sto(|s| s.rows.set(Arc::new(Vec::new())));
    }
    spawn_local(fetch_first_page(ctx, plan, q, archived));
}

async fn fetch_first_page(ctx: AppCtx, plan: FetchPlan, q: MatchQuery, archived: bool) {
    let args = QueryArgs {
        query: PageQuery {
            offset: 0,
            limit: PAGE_SIZE,
            before: None,
            filter: &q,
            include_archived: archived,
        },
    };
    let res =
        reply(bridge::cmd_reply_with("get-match-page", &args, tree_de::match_page_reply).await);
    let current = book(|b| b.fetch_seq == plan.seq);
    match res {
        Ok(page) => {
            let same_scope = FetchFrame::now(ctx).streamer == plan.streamer
                && store::current_filter_key() == plan.filter_key;
            if current && same_scope {
                apply_first_page(ctx, &plan, page);
            }
        }
        Err(err) if current => first_page_failed(ctx, &plan, &err),
        Err(_) => {}
    }
    book(|b| {
        if b.fetch_seq == plan.seq {
            b.in_flight = None;
        }
    });
}

fn apply_first_page(ctx: AppCtx, plan: &FetchPlan, page: MatchPageReply) {
    let same_scope =
        book(|b| b.loaded && b.cache_scope.as_deref() == Some(plan.flight_key.as_str()));
    let (old, old_total, limit) = sto(|s| {
        (
            s.rows.get_untracked(),
            s.total.get_untracked(),
            s.display_limit.get_untracked(),
        )
    });
    let fresh: Vec<Row> = page.records.into_iter().map(Arc::new).collect();
    // 同一范围内的版本号刷新：保住「加载更早」已翻出的记录与显示上限（D1-17）
    let merged = if same_scope {
        store::merge_refreshed(&old, old_total, &fresh, page.total, PAGE_SIZE, |r| {
            row_key(r)
        })
    } else {
        None
    };
    let was_merged = merged.is_some();
    // 笔记编辑中的那一行跳过重建（TS `matchNoteEditing`），新内容失焦保存后再换上（NEW-hmui-b2-06）
    let editing = super::detail::editing_note_key();
    let (rows, deferred) =
        store::reuse_unchanged(&old, merged.unwrap_or(fresh), editing.as_deref());
    let total = store::total_from_page(page.total, rows.len());
    book(|b| {
        b.cache_scope = Some(plan.flight_key.clone());
        b.loaded = true;
        b.cache_streamer = Some(plan.streamer);
        if let Some(timer) = b.retry_timer.take() {
            timer.clear();
        }
        b.retry_delay_ms = RETRY_BASE_MS;
        b.key.clear();
        b.deferred_row = deferred;
    });
    // 逐回合复盘缓存只留当前记录里的键（数据清空 / 换了一代数据时连在途回包一起作废，审阅 A07）
    sto(|s| s.board.maybe_update(|b| b.retain_rows(&rows)));
    sto(|s| {
        s.rows.set(Arc::new(rows));
        s.total.set(total);
        // 勾了「含归档」时宿主不再回报归档局数（范围内已含），保留上一次问到的
        if page.archived.is_some() {
            s.archived.set(page.archived);
        }
        s.display_limit.set(if was_merged {
            limit.max(PAGE_SIZE)
        } else {
            PAGE_SIZE
        });
        s.load_error.set(false);
        s.loading.set(false);
        // 统计卡片的自拉取数据（原型矩阵）跟着重拉（TS 在这里调 refreshArchetypeMatrix）
        s.rev.update(|r| *r += 1);
    });
    refresh_summary();
    refresh_archive(ctx);
}

fn first_page_failed(ctx: AppCtx, plan: &FetchPlan, err: &BridgeError) {
    // 退避重试期间只在第一次失败时落日志
    if !sto(|s| s.load_error.get_untracked()) {
        bridge::report_error("get-match-page", err);
    }
    book(|b| {
        b.key.clear();
        b.loaded = false;
        if plan.streamer {
            b.cache_streamer = Some(true);
        }
    });
    sto(|s| {
        s.load_error.set(true);
        s.loading.set(false);
        // 主播模式下继续保持空缓存，绝不回显未脱敏旧值
        if plan.streamer {
            s.rows.set(Arc::new(Vec::new()));
        }
    });
    schedule_retry(ctx);
}

/// `scheduleMatchesRetry`：已有计时器不再排；间隔翻倍封顶 30 s。
fn schedule_retry(ctx: AppCtx) {
    let delay = book(|b| {
        if b.retry_timer.is_some() {
            return None;
        }
        let delay = b.retry_delay_ms;
        b.retry_delay_ms = next_delay(delay);
        Some(delay)
    });
    let Some(delay) = delay else {
        return;
    };
    let handle = crate::timers::timeout(
        move || {
            book(|b| b.retry_timer = None);
            maybe_refetch(ctx, true);
        },
        Duration::from_millis(delay),
    );
    if let Ok(handle) = handle {
        book(|b| b.retry_timer = Some(handle));
    }
}

/// 错误空态 / 页顶横幅的「重试」：立即重拉，不等退避计时器（IR-E-14 / IR2-E-08）。
pub(super) fn retry_now(ctx: AppCtx) {
    sto(|s| s.loading.set(true));
    maybe_refetch(ctx, true);
}

/// 筛选 / 统计范围变更（`bumpMatchFilters`）：清缓存、表格骨架、分页与摘要并行重拉。
pub(super) fn bump(ctx: AppCtx) {
    super::replay::stop_play();
    let key = store::current_filter_key();
    let failed = book(|b| {
        if let Some(timer) = b.summary_retry_timer.take() {
            timer.clear();
        }
        b.summary_retry_delay_ms = RETRY_BASE_MS;
        // invalidateMatchSummaryReq：失效旧请求并释放在途键（R06）
        b.summary_seq += 1;
        b.summary_in_flight = None;
        b.fetch_seq += 1;
        b.key.clear();
        b.loaded = false;
        summary_failed_for(&b.summary_failed_key, &key)
    });
    sto(|s| {
        s.rows.set(Arc::new(Vec::new()));
        s.total.set(0);
        // 新筛选键还没有摘要：界面走「加载中」骨架，不拿旧筛选的数字顶（IR2-A-01）；切回刚失败过的键则写
        // 「统计暂不可用，正在重试」（失败态按键现算，TS `matchSummaryFailed`）
        s.summary.set(None);
        s.summary_failed.set(failed);
        s.display_limit.set(PAGE_SIZE);
        s.loading.set(true);
    });
    maybe_refetch(ctx, true);
    refresh_summary();
}

/* ───────────────────────── 摘要 ───────────────────────── */

/// `refreshMatchSummary`：同一筛选键在途不重发；失败保留同键旧摘要并按键退避。
pub(super) fn refresh_summary() {
    let (q, archived) = store::current_query();
    let key = store::filter_key(&q, archived);
    let Some(seq) = book(|b| b.begin_summary(&key)) else {
        return;
    };
    spawn_local(async move {
        let args = QueryArgs {
            query: FilterQuery {
                filter: &q,
                include_archived: archived,
            },
        };
        let res = reply(bridge::cmd_reply::<_, MatchSummary>("get-match-summary", &args).await);
        let accept = book(|b| b.summary_seq == seq) && key == store::current_filter_key();
        match res {
            Ok(summary) if accept => apply_summary(summary),
            Err(err) if accept => summary_failed(&key, &err),
            _ => {}
        }
        book(|b| b.settle_summary(seq));
    });
}

fn apply_summary(summary: MatchSummary) {
    book(|b| {
        b.summary_failed_key.clear();
        if let Some(timer) = b.summary_retry_timer.take() {
            timer.clear();
        }
        b.summary_retry_delay_ms = RETRY_BASE_MS;
    });
    // 下拉选项读宿主 `filterOptions`（恒给）；旧宿主没有时退回 `facets`
    let facets = summary
        .filter_options
        .clone()
        .unwrap_or_else(|| summary.facets.clone());
    sto(|s| {
        s.facets.set(Some(Arc::new(facets)));
        s.summary.set(Some(Arc::new(summary)));
        s.summary_failed.set(false);
    });
}

fn summary_failed(key: &str, err: &BridgeError) {
    schedule_summary_retry(key.to_owned());
    if book(|b| b.note_summary_failure(key)) {
        bridge::report_error("get-match-summary", err);
    }
    // 失败键此刻就是当前键：信号必为真（已为真时不再通知，退避期间不白白重画骨架）
    sto(|s| {
        if !s.summary_failed.get_untracked() {
            s.summary_failed.set(true);
        }
    });
}

fn schedule_summary_retry(key: String) {
    let delay = book(|b| {
        if b.summary_retry_timer.is_some() {
            return None;
        }
        let delay = b.summary_retry_delay_ms;
        b.summary_retry_delay_ms = next_delay(delay);
        Some(delay)
    });
    let Some(delay) = delay else {
        return;
    };
    let handle = crate::timers::timeout(
        move || {
            book(|b| b.summary_retry_timer = None);
            if key == store::current_filter_key() {
                refresh_summary();
            }
        },
        Duration::from_millis(delay),
    );
    if let Ok(handle) = handle {
        book(|b| b.summary_retry_timer = Some(handle));
    }
}

/* ───────────────────────── 加载更早（paging.ts） ───────────────────────── */

/// 先放宽本地显示上限；本地都显示了再带游标 `before`（缓存最旧一条的键，R-28）向后翻一页并按键去重。
pub(super) async fn load_older(ctx: AppCtx, tr: Tr) {
    let (len, limit, total) = sto(|s| {
        (
            s.rows.with_untracked(|r| r.len()),
            s.display_limit.get_untracked(),
            s.total.get_untracked(),
        )
    });
    if len > limit {
        // 只是多显示几条本地已有的记录：明细表按键 diff，只追加
        sto(|s| s.display_limit.set(limit + DISPLAY_STEP));
        return;
    }
    if !store::can_load_older(len, total) {
        return;
    }
    let streamer = FetchFrame::now(ctx).streamer;
    let seq = book(|b| b.fetch_seq);
    let (q, archived) = store::current_query();
    let filter_key = store::filter_key(&q, archived);
    let oldest = sto(|s| s.rows.with_untracked(|r| r.first().map(|row| row_key(row))));
    let args = QueryArgs {
        query: PageQuery {
            offset: len,
            limit: PAGE_SIZE,
            before: oldest.as_deref(),
            filter: &q,
            include_archived: archived,
        },
    };
    let res =
        reply(bridge::cmd_reply_with("get-match-page", &args, tree_de::match_page_reply).await);
    match res {
        Ok(page) => {
            let stale = book(|b| b.fetch_seq) != seq
                || FetchFrame::now(ctx).streamer != streamer
                || store::current_filter_key() != filter_key;
            if stale {
                return;
            }
            let older: Vec<Row> = page.records.into_iter().map(Arc::new).collect();
            sto(|s| {
                let merged = s.rows.with_untracked(|r| store::prepend_older(r, older));
                let total = store::total_from_page(page.total, merged.len());
                s.rows.set(Arc::new(merged));
                s.total.set(total);
                if page.archived.is_some() {
                    s.archived.set(page.archived);
                }
                s.display_limit.update(|d| *d += DISPLAY_STEP);
            });
        }
        Err(err) => {
            // 宿主拒绝：toast + 行内双写，按钮保持可再点（R-07）
            bridge::report_error("get-match-page", &err);
            let dict = tr.now();
            toast(ToastKind::Err, dict.text("toast.loadMoreFailed"));
            sto(|s| {
                s.io_msg
                    .set(Some((IoKind::Err, dict.text("matches.loadOlderFailed"))));
            });
        }
    }
}

/* ───────────────────────── 归档概览（archiveOverview.ts） ───────────────────────── */

/// 同一战绩版本号只拉一次（筛选 / 范围变化引起的分页重拉不再问，IR2-D-05）；失败保留上一份，版本号
/// 记账作废，下一次分页成功时再试。
fn refresh_archive(ctx: AppCtx) {
    let rev = FetchFrame::now(ctx).revision;
    let seq = book(|b| {
        if b.archive_rev == Some(rev) {
            return None;
        }
        b.archive_rev = Some(rev);
        b.archive_seq += 1;
        Some(b.archive_seq)
    });
    let Some(seq) = seq else {
        return;
    };
    spawn_local(async move {
        let res =
            reply(bridge::cmd_reply::<_, ArchiveSummaryReply>("get-archive-summary", &()).await);
        if book(|b| b.archive_seq) != seq {
            return;
        }
        match res {
            Ok(data) => sto(|s| s.archive.set(Some(Arc::new(data)))),
            Err(err) => {
                book(|b| b.archive_rev = None);
                bridge::report_error("get-archive-summary", &err);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(streamer: bool, result: &str, revision: i64) -> FetchFrame {
        FetchFrame {
            ready: true,
            streamer,
            result: result.to_owned(),
            revision,
        }
    }

    #[test]
    fn initial_fetch_then_dedupes_until_settled() {
        let mut b = Book::default();
        let f = frame(false, "", 1);
        let plan = b.plan_fetch(&f, false, true, "K").expect("首拉");
        assert_eq!(plan.seq, 1);
        assert_eq!(plan.flight_key, "0|K");
        assert!(!plan.clear);
        assert_eq!(b.key, "initial|0|K");
        assert_eq!(b.plan_fetch(&f, false, true, "K"), None, "同键不重发");
        // 首拉成功后普通帧不再拉
        b.loaded = true;
        b.key.clear();
        b.in_flight = None;
        assert_eq!(b.plan_fetch(&f, false, true, "K"), None);
    }

    #[test]
    fn force_and_terminal_edges_follow_ts() {
        let mut b = Book {
            loaded: true,
            last_streamer: Some(false),
            ..Book::default()
        };
        let plan = b
            .plan_fetch(&frame(false, "", 7), true, true, "K")
            .expect("强制");
        assert_eq!(b.key, "force:7|0|K");
        assert_eq!(
            b.plan_fetch(&frame(false, "", 7), true, true, "K"),
            None,
            "同一版本号的强制重拉在途不重发"
        );
        assert_eq!(plan.seq, b.fetch_seq);
        // 进入终局：一局一次
        b.key.clear();
        b.in_flight = None;
        assert!(b
            .plan_fetch(&frame(false, "WON", 7), false, true, "K")
            .is_some());
        b.key.clear();
        b.in_flight = None;
        assert_eq!(
            b.plan_fetch(&frame(false, "WON", 7), false, true, "K"),
            None
        );
    }

    #[test]
    fn invisible_refresh_only_marks_stale_but_privacy_always_fetches() {
        let mut b = Book {
            loaded: true,
            last_streamer: Some(false),
            ..Book::default()
        };
        assert_eq!(b.plan_fetch(&frame(false, "", 3), true, false, "K"), None);
        assert!(b.stale, "不可见时只标脏（IR2-H-05）");
        let plan = b
            .plan_fetch(&frame(true, "", 3), false, false, "K")
            .expect("主播模式切换照常拉");
        assert!(plan.clear, "缓存不是脱敏的：先清空");
        assert!(!b.stale);
        assert_eq!(b.key, "privacy|1|K");
    }

    #[test]
    fn non_force_skips_same_flight_key() {
        let mut b = Book {
            in_flight: Some("0|K".to_owned()),
            ..Book::default()
        };
        assert_eq!(
            b.plan_fetch(&frame(false, "", 1), false, true, "K"),
            None,
            "筛选变更后的普通渲染不再多发一次同筛选全量（R-26）"
        );
        assert!(b
            .plan_fetch(&frame(false, "", 1), true, true, "K")
            .is_some());
    }

    #[test]
    fn summary_requests_own_their_key() {
        let mut b = Book::default();
        let seq = b.begin_summary("K").expect("占键");
        assert_eq!(b.begin_summary("K"), None, "同键在途");
        let other = b.begin_summary("K2").expect("换键照发");
        b.settle_summary(seq);
        assert_eq!(b.summary_in_flight.as_deref(), Some("K2"), "旧回包不清新键");
        b.settle_summary(other);
        assert_eq!(b.summary_in_flight, None);
    }

    /// NEW-hmui-b2-03：摘要失败态按键现算——「失败键 A → 改到 B（在途，回包作废）→ 改回 A」时立刻是失败态；A 再失败
    /// 不重复落日志；摘要成功清掉失败键。
    #[test]
    fn summary_failure_state_follows_the_current_key() {
        let mut b = Book::default();
        assert!(!summary_failed_for(&b.summary_failed_key, "A"), "没失败过");
        assert!(b.note_summary_failure("A"), "A 首次失败：落日志");
        assert!(summary_failed_for(&b.summary_failed_key, "A"));
        assert!(
            !summary_failed_for(&b.summary_failed_key, "B"),
            "改到 B：加载中"
        );
        assert!(
            summary_failed_for(&b.summary_failed_key, "A"),
            "B 的回包作废后改回 A：立刻写「统计暂不可用」，不停在加载中"
        );
        assert!(!b.note_summary_failure("A"), "A 再失败：不重复落日志");
        assert!(b.note_summary_failure("B"), "B 失败：换键算首次");
        assert!(!summary_failed_for(&b.summary_failed_key, "A"));
        b.summary_failed_key.clear();
        assert!(
            !summary_failed_for(&b.summary_failed_key, ""),
            "空键不算失败"
        );
    }

    #[test]
    fn page_query_serializes_like_ts() {
        let q = MatchQuery {
            game_type: "GT_RANKED".into(),
            ..MatchQuery::default()
        };
        let args = QueryArgs {
            query: PageQuery {
                offset: 200,
                limit: PAGE_SIZE,
                before: Some("k"),
                filter: &q,
                include_archived: true,
            },
        };
        let v = serde_json::to_value(&args).expect("序列化");
        assert_eq!(v["query"]["offset"], 200);
        assert_eq!(v["query"]["before"], "k");
        assert_eq!(v["query"]["gameType"], "GT_RANKED");
        assert_eq!(v["query"]["coinPlay"], "");
        assert_eq!(v["query"]["includeArchived"], true);
        let summary = serde_json::to_value(QueryArgs {
            query: FilterQuery {
                filter: &q,
                include_archived: false,
            },
        })
        .expect("序列化");
        assert_eq!(summary["query"]["includeArchived"], false);
        assert!(summary["query"].get("offset").is_none());
    }

    #[test]
    fn failed_envelope_becomes_rejected() {
        let res: Result<IpcReply<bool>, BridgeError> = Ok(IpcReply::Failed(
            hm_contract::ipc::IpcResult::failure("forbidden"),
        ));
        assert_eq!(
            reply(res),
            Err(BridgeError::Rejected("forbidden".to_owned()))
        );
        assert_eq!(reply(Ok(IpcReply::Data(true))), Ok(true));
    }
}
