//! 战绩列表按持久化 revision 单飞刷新；修订期间继续累积目标版本。
//! 同一分页接口返回快照或窗口增量，旧页必须绑定已应用版本，失效时整体换成新快照。
//! 明细与回放按脏键失效，摘要按筛选键合并在途请求，失败沿用现有退避。

use crate::app::MainMatchSummary as MatchSummary;
use std::sync::Arc;
use std::time::Duration;

use hm_contract::ipc::{IpcReply, MatchPageReply, MatchPageRow};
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

/// 分页查询：初始快照、已加载窗口的增量或绑定版本的更早页。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PageQuery<'a> {
    limit: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    before: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    base_revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    since_revision: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    oldest_key: Option<&'a str>,
    #[serde(flatten)]
    filter: &'a MatchQuery,
    include_archived: bool,
}

/// 不带筛选的最新 `limit` 局（首页「上一局 / 最近对局」；不含归档，不绑定本页的分页版本）。
pub(crate) async fn latest_rows(limit: usize) -> Result<Vec<MatchPageRow>, BridgeError> {
    let filter = MatchQuery::default();
    let args = QueryArgs {
        query: PageQuery {
            limit,
            before: None,
            base_revision: None,
            since_revision: None,
            oldest_key: None,
            filter: &filter,
            include_archived: false,
        },
    };
    reply(bridge::cmd_reply_with("get-match-page", &args, crate::tree_de::match_page).await)
        .map(|page| page.records)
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
    pub(super) revision: i64,
}

impl FetchFrame {
    pub(super) fn of(state: Option<&MainState>) -> Self {
        state.map_or_else(Self::default, |s| Self {
            ready: true,
            streamer: s.settings.streamer_mode,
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
    since_revision: Option<u64>,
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
        self.target_rev = self.target_rev.max(f.revision.max(0) as u64);
        let mode_changed = self.last_streamer != Some(f.streamer);
        self.last_streamer = Some(f.streamer);
        let flight_key = format!("{}|{filter_key}", u8::from(f.streamer));
        let same_scope = self.loaded && self.cache_scope.as_deref() == Some(flight_key.as_str());
        let pending = !same_scope || self.applied_rev.is_none_or(|r| r < self.target_rev);
        if !force && !pending {
            return None;
        }
        if self.loaded && !mode_changed && !visible {
            self.stale = true;
            return None;
        }
        // 强制重试也不打断同范围在途请求；最新 revision 已记入 target_rev。
        if self.in_flight.as_deref() == Some(flight_key.as_str()) {
            return None;
        }
        self.stale = false;
        self.fetch_seq += 1;
        self.in_flight = Some(flight_key.clone());
        let clear = f.streamer && self.cache_streamer != Some(true);
        if clear {
            // 旧内容随隐私切换清空，不能再把旧 scope / revision 当作有效缓存。
            // 请求未回就切回原模式时必须重新取快照，并让旧请求代次失效。
            self.loaded = false;
            self.cache_scope = None;
            self.applied_rev = None;
        }
        Some(FetchPlan {
            seq: self.fetch_seq,
            streamer: f.streamer,
            filter_key: filter_key.to_owned(),
            flight_key,
            clear,
            since_revision: same_scope.then_some(self.applied_rev).flatten(),
        })
    }

    /// 摘要请求占键：同键在途则跳过，否则返回本次序号（`beginMatchSummaryReq`）。
    fn begin_summary(&mut self, key: &str) -> Option<u64> {
        if self.summary_in_flight.as_deref() == Some(key) {
            self.summary_pending = true;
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
    Effect::new(move |_| {
        if frame.get().ready {
            maybe_refetch(ctx, false);
        }
    });
    let visibility = window_event_listener_untyped("visibilitychange", move |_| {
        if !doc_hidden() && book(|b| b.stale) {
            maybe_refetch(ctx, true);
        }
    });
    on_cleanup(move || visibility.remove());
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
        sto(|s| {
            s.rows.set(Arc::new(Vec::new()));
            s.details.update(|d| d.clear());
            s.board.maybe_update(|b| b.retain_rows(&[]));
        });
    }
    spawn_local(fetch_first_page(ctx, plan, q, archived));
}

async fn fetch_first_page(ctx: AppCtx, plan: FetchPlan, q: MatchQuery, archived: bool) {
    let oldest = sto(|s| s.rows.with_untracked(|r| r.first().map(|row| row_key(row))));
    let args = QueryArgs {
        query: PageQuery {
            limit: PAGE_SIZE,
            before: None,
            base_revision: None,
            since_revision: plan.since_revision,
            oldest_key: plan.since_revision.and(oldest.as_deref()),
            filter: &q,
            include_archived: archived,
        },
    };
    let res =
        reply(bridge::cmd_reply_with("get-match-page", &args, crate::tree_de::match_page).await);
    let current = book(|b| b.fetch_seq == plan.seq)
        && FetchFrame::now(ctx).streamer == plan.streamer
        && store::current_filter_key() == plan.filter_key;
    let mut accepted = false;
    match res {
        Ok(page) if current => {
            apply_page(ctx, &plan, page, false);
            accepted = true;
        }
        Err(err) if current => first_page_failed(ctx, &plan, &err),
        _ => {}
    }
    finish_page(ctx, plan.seq, accepted);
}

fn finish_page(ctx: AppCtx, seq: u64, accepted: bool) {
    let follow = book(|b| {
        if b.fetch_seq != seq {
            return false;
        }
        b.in_flight = None;
        accepted && b.applied_rev.is_some_and(|r| r < b.target_rev)
    });
    if follow {
        maybe_refetch(ctx, false);
    }
}

fn apply_page(ctx: AppCtx, plan: &FetchPlan, page: MatchPageReply, older: bool) {
    let (old, limit) = sto(|s| (s.rows.get_untracked(), s.display_limit.get_untracked()));
    let fresh: Vec<Row> = page.records.into_iter().map(Arc::new).collect();
    let editing = super::detail::editing_note_key();
    let sort = sto(|s| s.query.with_untracked(|q| q.sort));
    let merged = store::merge_page(&old, fresh, &page.removed_keys, page.reset, sort);
    let (rows, deferred) = store::reuse_unchanged(&old, merged, editing.as_deref());
    let total = store::total_from_page(page.total, rows.len());
    book(|b| {
        b.cache_scope = Some(plan.flight_key.clone());
        b.loaded = true;
        b.applied_rev = Some(page.revision);
        b.target_rev = b.target_rev.max(page.revision);
        b.cache_streamer = Some(plan.streamer);
        if let Some(timer) = b.retry_timer.take() {
            timer.clear();
        }
        b.retry_delay_ms = RETRY_BASE_MS;
        b.deferred_row = deferred;
    });
    super::detail::invalidate(&rows, &page.removed_keys, page.reset, editing.as_deref());
    sto(|s| {
        s.rows.set(Arc::new(rows));
        s.total.set(total);
        if page.archived.is_some() {
            s.archived.set(page.archived);
        }
        s.display_limit.set(if page.reset {
            DISPLAY_STEP
        } else if older {
            limit + DISPLAY_STEP
        } else {
            limit.max(DISPLAY_STEP)
        });
        s.load_error.set(false);
        s.loading.set(false);
        s.rev.set(page.revision);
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
    if let Some(handle) = handle {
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
        b.loaded = false;
        b.applied_rev = None;
        b.in_flight = None;
        b.summary_pending = false;
        summary_failed_for(&b.summary_failed_key, &key)
    });
    sto(|s| {
        s.rows.set(Arc::new(Vec::new()));
        s.details.update(|d| d.clear());
        s.board.maybe_update(|b| b.retain_rows(&[]));
        s.total.set(0);
        // 新筛选键还没有摘要：界面走「加载中」骨架，不拿旧筛选的数字顶（IR2-A-01）；切回刚失败过的键则写
        // 「统计暂不可用，正在重试」（失败态按键现算，TS `matchSummaryFailed`）
        s.summary.set(None);
        s.summary_failed.set(failed);
        s.display_limit.set(DISPLAY_STEP);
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
        let res = reply(
            bridge::cmd_reply_with("get-match-summary", &args, crate::tree_de::match_summary).await,
        );
        let accept = book(|b| b.summary_seq == seq) && key == store::current_filter_key();
        match res {
            Ok(summary) if accept => apply_summary(summary),
            Err(err) if accept => summary_failed(&key, &err),
            _ => {}
        }
        let again = book(|b| {
            if b.summary_seq != seq {
                return false;
            }
            b.settle_summary(seq);
            std::mem::take(&mut b.summary_pending)
        });
        if again {
            refresh_summary();
        }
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
    // 下拉选项读宿主 `filterOptions`
    let facets = summary.filter_options.clone().map(Arc::new);
    sto(|s| {
        s.facets.set(facets);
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
    if let Some(handle) = handle {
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
    let (q, archived) = store::current_query();
    let filter_key = store::filter_key(&q, archived);
    let flight_key = format!("{}|{filter_key}", u8::from(streamer));
    let Some((seq, base_revision)) = book(|b| {
        if b.in_flight.is_some() {
            return None;
        }
        let revision = b.applied_rev?;
        b.fetch_seq += 1;
        b.in_flight = Some(flight_key.clone());
        Some((b.fetch_seq, revision))
    }) else {
        return;
    };
    let plan = FetchPlan {
        seq,
        streamer,
        filter_key,
        flight_key,
        clear: false,
        since_revision: None,
    };
    let oldest = sto(|s| s.rows.with_untracked(|r| r.first().map(|row| row_key(row))));
    let args = QueryArgs {
        query: PageQuery {
            limit: PAGE_SIZE,
            before: oldest.as_deref(),
            base_revision: Some(base_revision),
            since_revision: None,
            oldest_key: None,
            filter: &q,
            include_archived: archived,
        },
    };
    let res =
        reply(bridge::cmd_reply_with("get-match-page", &args, crate::tree_de::match_page).await);
    let current = book(|b| b.fetch_seq == seq)
        && FetchFrame::now(ctx).streamer == streamer
        && store::current_filter_key() == plan.filter_key;
    match res {
        Ok(page) if current => apply_page(ctx, &plan, page, true),
        Err(err) if current => {
            bridge::report_error("get-match-page", &err);
            let dict = tr.now();
            toast(ToastKind::Err, dict.text("toast.loadMoreFailed"));
            sto(|s| {
                s.io_msg
                    .set(Some((IoKind::Err, dict.text("matches.loadOlderFailed"))))
            });
        }
        _ => {}
    }
    finish_page(ctx, seq, current);
}

/* ───────────────────────── 归档概览（archiveOverview.ts） ───────────────────────── */

/// 同一战绩版本号只拉一次（筛选 / 范围变化引起的分页重拉不再问，IR2-D-05）；失败保留上一份，版本号
/// 记账作废，下一次分页成功时再试。
fn refresh_archive(_ctx: AppCtx) {
    let rev = book(|b| b.applied_rev).unwrap_or_default();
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
        let res = reply(
            bridge::cmd_reply_with("get-archive-summary", &(), crate::tree_de::archive_summary)
                .await,
        );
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
    use hm_contract::ipc::IpcErrorCode;

    fn frame(streamer: bool, revision: i64) -> FetchFrame {
        FetchFrame {
            ready: true,
            streamer,
            revision,
        }
    }

    #[test]
    fn revisions_coalesce_while_in_flight_and_never_regress() {
        let mut b = Book::default();
        let plan = b.plan_fetch(&frame(false, 1), false, true, "K").unwrap();
        assert_eq!(plan.since_revision, None);
        assert_eq!(b.plan_fetch(&frame(false, 4), true, true, "K"), None);
        assert_eq!(b.target_rev, 4);
        b.loaded = true;
        b.cache_scope = Some("0|K".into());
        b.applied_rev = Some(2);
        b.in_flight = None;
        let next = b.plan_fetch(&frame(false, 1), false, true, "K").unwrap();
        assert_eq!(next.since_revision, Some(2));
        assert_eq!(b.target_rev, 4);
        b.in_flight = None;
        b.applied_rev = Some(4);
        assert!(b.plan_fetch(&frame(false, 3), false, true, "K").is_none());
    }

    #[test]
    fn invisible_revision_waits_but_privacy_starts_a_snapshot() {
        let mut b = Book {
            loaded: true,
            cache_scope: Some("0|K".into()),
            applied_rev: Some(1),
            last_streamer: Some(false),
            ..Book::default()
        };
        assert!(b.plan_fetch(&frame(false, 3), false, false, "K").is_none());
        assert!(b.stale);
        let plan = b.plan_fetch(&frame(true, 3), false, false, "K").unwrap();
        assert!(plan.clear);
        assert_eq!(plan.since_revision, None);
        assert!(!b.loaded);
        assert_eq!(b.applied_rev, None);
        let returned = b
            .plan_fetch(&frame(false, 3), false, true, "K")
            .expect("主播快照未回就切回：旧缓存已清，仍须取普通模式快照");
        assert!(returned.seq > plan.seq, "主播模式的在途回包失效");
        assert_eq!(returned.since_revision, None);
        assert_eq!(returned.flight_key, "0|K");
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
                limit: PAGE_SIZE,
                before: Some("k"),
                base_revision: Some(7),
                since_revision: None,
                oldest_key: None,
                filter: &q,
                include_archived: true,
            },
        };
        let v = serde_json::to_value(&args).expect("序列化");
        assert_eq!(v["query"]["baseRevision"], 7);
        assert!(v["query"].get("sinceRevision").is_none());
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
            hm_contract::ipc::IpcResult::failure(IpcErrorCode::Forbidden),
        ));
        assert_eq!(
            reply(res),
            Err(BridgeError::Rejected("forbidden".to_owned()))
        );
        assert_eq!(reply(Ok(IpcReply::Data(true))), Ok(true));
    }
}
