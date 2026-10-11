//! 战绩页的页内状态与纯函数（对照 `appMatches/state.ts` 的 `st`、`filters.ts` 的筛选键、
//! `src/shared/matches.ts` 的分页 / 合并 / 记录键口径）。
//!
//! 状态分两份：
//!
//! - [`PageStore`]：界面要订阅的部分，字段一律是 `ArcRwSignal`（不挂在页面的响应式 Owner 上，壳切走本页
//!   销毁组件后照样活着，异步回包随时可写）；页面经 [`sto`] 访问，[`MatchesCtx`] 的五个信号也包同一份；
//! - [`Book`]：请求编排的记账（序号、在途键、退避间隔、计时器），不进界面，`RefCell` 里读写，借用绝不跨
//!   `await`、也不在借用期间写信号。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use hm_contract::ipc::{ArchiveSummaryReply, MatchPageRow};
use hm_contract::types::{MatchReplayVM, MatchSummary, MatchSummaryFacets};
use leptos::prelude::*;
use serde::Serialize;

use super::{MatchQuery, MatchesCtx};

/// 一行战绩（`get-match-page` 的元素；`Arc` 让列表重排 / 合并只拷指针）。
pub(super) type Row = Arc<MatchPageRow>;
/// 已加载的记录：**按时间升序**（与 TS `st.matchesCache` 同序，「加载更早」往前拼），展示时倒过来。
pub(super) type Rows = Arc<Vec<Row>>;

/// 每次向宿主请求的条数（`MATCH_PAGE_SIZE`，D-10）。
pub(super) const PAGE_SIZE: usize = 200;
/// 「加载更早」每次放宽的本地显示上限（`MATCH_DISPLAY_STEP`）。
pub(super) const DISPLAY_STEP: usize = 200;
/// 渲染层缓存上限（`MATCH_CACHE_MAX` = 活动集上限 2000）：到了就不再向后翻页。
pub(super) const CACHE_MAX: usize = 2000;
/// 明细表列数（index.html `#matches-table thead th` 七列；明细行 `colspan` 用）。
pub(super) const TABLE_COLS: &str = "7";
/// 退避起点 / 上限（ms）。
pub(super) const RETRY_BASE_MS: u64 = 1000;
pub(super) const RETRY_MAX_MS: u64 = 30_000;

/// `{ key }`（按战绩键的命令：`import-opp-from-match` / `get-match-replay`，TS `IPC_ARG_NAMES` 的 `key`）。
#[derive(Serialize)]
pub(super) struct KeyArgs<'a> {
    pub(super) key: &'a str,
}

/// 页头行内提示的色档（`setIoMsg(kind)`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum IoKind {
    Ok,
    Err,
    Info,
}

/// 逐回合复盘区的状态（`boardReplay.ts` 的 `BoardReplayState`），按战绩键存。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Board {
    Loading,
    Ready {
        vm: Arc<MatchReplayVM>,
        index: usize,
    },
    /// 错误码（`notfound` / `corrupt` / 其余一律「读取失败」）
    Error(String),
}

/// 界面订阅的页内状态（对照 TS `st` 中进渲染的部分 + 各分节模块的小状态）。
pub(super) struct PageStore {
    /* 筛选（十个控件 + 统计范围；文本框的未提交草稿单独放） */
    pub(super) query: ArcRwSignal<MatchQuery>,
    pub(super) include_archived: ArcRwSignal<bool>,
    /// 对手名输入框的当前文字（去抖 280 ms 后才提交进 `query`）
    pub(super) opp_text: ArcRwSignal<String>,
    /// 笔记筛选输入框的当前文字
    pub(super) note_text: ArcRwSignal<String>,
    /// 「更多筛选」第二行展开
    pub(super) more_open: ArcRwSignal<bool>,
    /// 页头「保留真实名称」勾选（导出 CSV / 单局回放共用）
    pub(super) preserve_names: ArcRwSignal<bool>,
    /* 分页 */
    pub(super) rows: ArcRwSignal<Rows>,
    /// 当前范围内命中筛选的总条数（含战棋；`matchesTotalFromPage` 兜底后）
    pub(super) total: ArcRwSignal<i64>,
    /// 归档局数（未勾「含归档」时宿主顺带回报；勾上后沿用上一次的数）
    pub(super) archived: ArcRwSignal<Option<i64>>,
    pub(super) display_limit: ArcRwSignal<usize>,
    /// 首页拉取失败（IR-E-14）：成功即清
    pub(super) load_error: ArcRwSignal<bool>,
    /// 表格区加载态（筛选变更在途，§5.5 `.is-loading` 骨架）
    pub(super) loading: ArcRwSignal<bool>,
    /* 摘要 */
    pub(super) summary: ArcRwSignal<Option<Arc<MatchSummary>>>,
    pub(super) summary_failed: ArcRwSignal<bool>,
    /// 最近一份筛选下拉选项（宿主 `filterOptions`）：筛选刚变、新摘要未到时下拉仍用它
    pub(super) facets: ArcRwSignal<Option<Arc<MatchSummaryFacets>>>,
    pub(super) rev: ArcRwSignal<u64>,
    /* 展开 / 回放 / 笔记 */
    pub(super) expanded: ArcRwSignal<HashSet<String>>,
    /// 逐步回放游标（战绩键 → 步；保插入序，方向键按它找「最近一个」）
    pub(super) steps: ArcRwSignal<Vec<(String, i64)>>,
    /// 正在自动播放的战绩键
    pub(super) playing: ArcRwSignal<Option<String>>,
    pub(super) board: ArcRwSignal<HashMap<String, Board>>,
    /// 本会话保存过的笔记（乐观更新；TS 直接改缓存里的记录对象）
    pub(super) notes: ArcRwSignal<HashMap<String, String>>,
    /* 页头 / 归档 */
    pub(super) io_msg: ArcRwSignal<Option<(IoKind, String)>>,
    pub(super) archive: ArcRwSignal<Option<Arc<ArchiveSummaryReply>>>,
    /* 笔记保存提示（审阅 A04） */
    /// 各行笔记栏的保存提示（记录键 → 提示；无键即不显示）：放在这里而不是组件里，明细行收起再展开、整行重建
    /// 后照样接得上在途保存的结局
    pub(super) note_hint: ArcRwSignal<HashMap<String, NoteHint>>,
}

impl PageStore {
    fn new() -> Self {
        Self {
            query: ArcRwSignal::new(MatchQuery::default()),
            include_archived: ArcRwSignal::new(false),
            opp_text: ArcRwSignal::new(String::new()),
            note_text: ArcRwSignal::new(String::new()),
            more_open: ArcRwSignal::new(false),
            preserve_names: ArcRwSignal::new(false),
            rows: ArcRwSignal::new(Arc::new(Vec::new())),
            total: ArcRwSignal::new(0),
            archived: ArcRwSignal::new(None),
            display_limit: ArcRwSignal::new(PAGE_SIZE),
            load_error: ArcRwSignal::new(false),
            loading: ArcRwSignal::new(false),
            summary: ArcRwSignal::new(None),
            summary_failed: ArcRwSignal::new(false),
            facets: ArcRwSignal::new(None),
            rev: ArcRwSignal::new(0),
            expanded: ArcRwSignal::new(HashSet::new()),
            steps: ArcRwSignal::new(Vec::new()),
            playing: ArcRwSignal::new(None),
            board: ArcRwSignal::new(HashMap::new()),
            notes: ArcRwSignal::new(HashMap::new()),
            io_msg: ArcRwSignal::new(None),
            archive: ArcRwSignal::new(None),
            note_hint: ArcRwSignal::new(HashMap::new()),
        }
    }
}

/// 请求编排的记账（TS `st` 中不进渲染的部分）。
#[derive(Debug)]
pub(super) struct Book {
    pub(super) loaded: bool,
    /// 上一次发出的分页请求键（`reason|主播|筛选键`），同键不重发
    pub(super) key: String,
    pub(super) last_result: String,
    pub(super) last_streamer: Option<bool>,
    pub(super) cache_streamer: Option<bool>,
    /// 当前缓存对应的（主播模式|筛选键）：版本号刷新时同一范围才合并保留更早页（D1-17）
    pub(super) cache_scope: Option<String>,
    pub(super) fetch_seq: u64,
    pub(super) in_flight: Option<String>,
    pub(super) retry_delay_ms: u64,
    pub(super) retry_timer: Option<crate::timers::Timer>,
    /// 本页不可见期间攒下的刷新（IR2-H-05）
    pub(super) stale: bool,
    /// 本页最近一次见到的 `matchesRevision`（不在本页期间涨了即补拉）
    pub(super) seen_rev: Option<i64>,
    pub(super) summary_seq: u64,
    pub(super) summary_in_flight: Option<String>,
    pub(super) summary_failed_key: String,
    pub(super) summary_retry_delay_ms: u64,
    pub(super) summary_retry_timer: Option<crate::timers::Timer>,
    /// 归档概览已拉取（或在途）的战绩版本号
    pub(super) archive_rev: Option<i64>,
    pub(super) archive_seq: u64,
    /// 方向键优先驱动的回放行
    pub(super) replay_focus: String,
    /// 笔记编辑中被跳过重建的那一行的新内容（[`reuse_unchanged`] 的暂存）：失焦保存成功后由 [`apply_deferred_row`]
    /// 换上；下一次首页刷新整体覆盖
    pub(super) deferred_row: Option<Row>,
    /// 笔记保存槽（记录键 → [`NoteSlot`]；代次在这里而不在组件里，重挂载不重置，审阅 A04）
    pub(super) note_slots: HashMap<String, NoteSlot>,
}

impl Default for Book {
    fn default() -> Self {
        Self {
            loaded: false,
            key: String::new(),
            last_result: String::new(),
            last_streamer: None,
            cache_streamer: None,
            cache_scope: None,
            fetch_seq: 0,
            in_flight: None,
            retry_delay_ms: RETRY_BASE_MS,
            retry_timer: None,
            stale: false,
            seen_rev: None,
            summary_seq: 0,
            summary_in_flight: None,
            summary_failed_key: String::new(),
            summary_retry_delay_ms: RETRY_BASE_MS,
            summary_retry_timer: None,
            archive_rev: None,
            archive_seq: 0,
            replay_focus: String::new(),
            deferred_row: None,
            note_slots: HashMap::new(),
        }
    }
}

thread_local! {
    static STORE: PageStore = PageStore::new();
    static BOOK: RefCell<Book> = RefCell::new(Book::default());
}

/// 访问页内状态（在视图闭包里读即订阅）。
pub(super) fn sto<R>(f: impl FnOnce(&PageStore) -> R) -> R {
    STORE.with(f)
}

/// 读写记账（借用期间不要写信号、不要 `await`）。
pub(super) fn book<R>(f: impl FnOnce(&mut Book) -> R) -> R {
    BOOK.with_borrow_mut(f)
}

/// 本页上下文：五个信号包同一份底账（每次进页新建一组 arena 句柄，底账不变）；`has_constructed` 是挂在
/// 页面 Owner 上的派生值（只在调用方是 [`super::MatchesPage`] 组件体时有 Owner）。
pub(super) fn matches_ctx() -> MatchesCtx {
    let constructed = Memo::new(|_| sto(|s| s.rows.with(|rows| has_constructed(rows.as_slice()))));
    sto(|s| MatchesCtx {
        summary: RwSignal::from(s.summary.clone()),
        summary_failed: RwSignal::from(s.summary_failed.clone()),
        query: RwSignal::from(s.query.clone()),
        include_archived: RwSignal::from(s.include_archived.clone()),
        rev: RwSignal::from(s.rev.clone()),
        has_constructed: constructed,
    })
}

/// 首页拉取失败且手上没有任何记录（IR-E-14 / IR2-E-08）；在视图闭包里调用即订阅。
pub(super) fn load_failed() -> bool {
    sto(|s| s.load_error.get() && s.rows.with(|r| r.is_empty()))
}

/* ───────────────────────── 筛选 ───────────────────────── */

/// 十个筛选控件（`ui.ts` 的 `BASE_FILTER_IDS` + `MORE_FILTER_IDS`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QField {
    GameType,
    MyClass,
    OppClass,
    Result,
    FormatType,
    Month,
    CoinPlay,
    Duration,
    OppName,
    Note,
}

impl QField {
    /// 展开后第二行的六个（「更多筛选 · n」只数这一行）。
    pub(super) const MORE: [QField; 6] = [
        QField::FormatType,
        QField::Month,
        QField::CoinPlay,
        QField::Duration,
        QField::OppName,
        QField::Note,
    ];
}

impl MatchQuery {
    pub(super) fn get(&self, field: QField) -> &str {
        match field {
            QField::GameType => &self.game_type,
            QField::MyClass => &self.my_class,
            QField::OppClass => &self.opp_class,
            QField::Result => &self.result,
            QField::FormatType => &self.format_type,
            QField::Month => &self.month,
            QField::CoinPlay => &self.coin_play,
            QField::Duration => &self.duration,
            QField::OppName => &self.opp_name,
            QField::Note => &self.note,
        }
    }

    pub(super) fn set(&mut self, field: QField, value: String) {
        let slot = match field {
            QField::GameType => &mut self.game_type,
            QField::MyClass => &mut self.my_class,
            QField::OppClass => &mut self.opp_class,
            QField::Result => &mut self.result,
            QField::FormatType => &mut self.format_type,
            QField::Month => &mut self.month,
            QField::CoinPlay => &mut self.coin_play,
            QField::Duration => &mut self.duration,
            QField::OppName => &mut self.opp_name,
            QField::Note => &mut self.note,
        };
        *slot = value;
    }

    /// 十个控件里有没有值（`anyFilterActive`：空态该显示哪一份）。
    pub(super) fn any_active(&self) -> bool {
        *self != MatchQuery::default()
    }

    /// 第二行已激活的筛选数（`moreFilterActiveCount`）。
    pub(super) fn more_active_count(&self) -> usize {
        QField::MORE
            .iter()
            .filter(|f| !self.get(**f).is_empty())
            .count()
    }
}

/// 筛选键（`matchFilterKey`）：十键 + 统计范围，`\0` 分隔。
pub(super) fn filter_key(q: &MatchQuery, include_archived: bool) -> String {
    let scope = if include_archived { "all" } else { "active" };
    [
        q.game_type.as_str(),
        q.my_class.as_str(),
        q.result.as_str(),
        q.opp_name.as_str(),
        q.format_type.as_str(),
        q.month.as_str(),
        q.opp_class.as_str(),
        q.note.as_str(),
        q.coin_play.as_str(),
        q.duration.as_str(),
        scope,
    ]
    .join("\0")
}

/// 当前筛选与统计范围（不订阅）。
pub(super) fn current_query() -> (MatchQuery, bool) {
    sto(|s| (s.query.get_untracked(), s.include_archived.get_untracked()))
}

/// 当前筛选键（不订阅）。
pub(super) fn current_filter_key() -> String {
    let (q, archived) = current_query();
    filter_key(&q, archived)
}

/// 下拉选项（`facetOptions` 的保留分支）：宿主 `filterOptions` 已并上发请求时的选中值；筛选刚变、
/// 新摘要未到时，当前选中值若不在旧选项里就补进去再排序，免得下拉把它清掉（R-05）。
pub(super) fn options_keeping(base: &[String], keep: &str) -> Vec<String> {
    let mut out = base.to_vec();
    if !keep.is_empty() && !out.iter().any(|v| v == keep) {
        out.push(keep.to_owned());
        out.sort();
    }
    out
}

/* ───────────────────────── 记录键 / 分页 ───────────────────────── */

/// 记录键（`matchUiRecordKey`）：宿主给的 `recordKey` 优先，旧形状退回 `source:` / `ts:`。
pub(super) fn row_key(row: &MatchPageRow) -> String {
    if let Some(key) = &row.record_key {
        return key.clone();
    }
    match &row.record.source_key {
        Some(source) => format!("source:{source}"),
        None => format!("ts:{}", row.record.ts),
    }
}

/// 还能不能向后翻页（`matchesCanLoadOlder`）：宿主还有更早记录，且本地缓存未达上限。
pub(super) fn can_load_older(cache_len: usize, total: i64) -> bool {
    (cache_len as i64) < total && cache_len < CACHE_MAX
}

/// 分页 total 兜底（`matchesTotalFromPage`）：不得低于本地已知条数，否则「加载更早」永久隐藏。
pub(super) fn total_from_page(page_total: i64, known_len: usize) -> i64 {
    page_total.max(known_len as i64)
}

/// 版本号刷新拿回最新一页时保住已翻出的更早记录（`mergeRefreshedMatchPage`，D1-17）。两边都按时间
/// 升序；返回合并后的缓存，`None` = 应整页替换（总数变少 / 新页不满一页 / 两页没有交集）。
pub(super) fn merge_refreshed<T: Clone>(
    prev: &[T],
    prev_total: i64,
    fresh: &[T],
    fresh_total: i64,
    page_size: usize,
    key_of: impl Fn(&T) -> String,
) -> Option<Vec<T>> {
    if prev.is_empty() || fresh.len() < page_size || fresh_total < prev_total {
        return None;
    }
    let first_fresh = key_of(fresh.first()?);
    let at = prev.iter().position(|r| key_of(r) == first_fresh)?;
    if at == 0 {
        return None;
    }
    let mut out = prev[..at].to_vec();
    out.extend_from_slice(fresh);
    Some(out)
}

/// 新列表里与旧列表同键且内容相同的行沿用旧的 `Arc`（明细表按「键 + 指针」做键控 diff：内容没变的行
/// 不重建，展开中的笔记草稿 / 回放状态保住；内容变了——侧车补录——才重画那一行）。
///
/// `editing`：焦点正在其笔记框里的那一行的键（TS「笔记编辑中跳过重建」）——它即便内容变了也沿用旧 `Arc`，整行连同
/// 未失焦的草稿、「已保存」提示、导入按钮三态都不重建；新内容作为第二个返回值暂存，失焦保存成功后再换上
/// （NEW-hmui-b2-06）。
pub(super) fn reuse_unchanged(
    old: &[Row],
    fresh: Vec<Row>,
    editing: Option<&str>,
) -> (Vec<Row>, Option<Row>) {
    if old.is_empty() {
        return (fresh, None);
    }
    let by_key: HashMap<String, &Row> = old.iter().map(|r| (row_key(r), r)).collect();
    let mut deferred = None;
    let rows = fresh
        .into_iter()
        .map(|row| {
            let key = row_key(&row);
            match by_key.get(&key) {
                Some(prev) if ***prev == *row => Arc::clone(prev),
                Some(prev) if editing == Some(key.as_str()) => {
                    deferred = Some(row);
                    Arc::clone(prev)
                }
                _ => row,
            }
        })
        .collect();
    (rows, deferred)
}

/// 把笔记编辑期间暂存的新行换上（TS 失焦保存后 `renderMatches()` 的兜底补渲染）：那一行已不在列表里（筛选变了、
/// 被新一页整体替换）时什么都不做。
pub(super) fn apply_deferred_row() {
    let Some(row) = book(|b| b.deferred_row.take()) else {
        return;
    };
    let key = row_key(&row);
    sto(|s| {
        let rows = s.rows.get_untracked();
        if let Some(at) = rows.iter().position(|r| row_key(r) == key) {
            let mut next = (*rows).clone();
            next[at] = row;
            s.rows.set(Arc::new(next));
        }
    });
}

/* ───────────────────────── 笔记自动保存（审阅 A04） ───────────────────────── */

/// 笔记栏的保存提示（`setNoteHint`）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum NoteHint {
    #[default]
    None,
    Saving,
    Saved,
    Failed,
}

/// 一条记录的笔记保存槽（按记录键存于 [`Book::note_slots`]；明细行收起再展开、整行重建都不重置代次）。
///
/// 每次失焦保存领一个按键单调递增的代次。同键**串行**：宿主每条命令各占一个阻塞线程，同键两次写抢存储锁的
/// 先后不保证与发出先后一致（旧值可能后落盘、盖掉新值），所以上一次回包前不发下一次，期间只记最新的待发值，
/// 回包后合并成一次发出。
///
/// 不变式：显示值 = 未失败的最高代次的值（待发 / 在途 / 已成功三者取代次最高）；三者皆空（全部失败或从未保存）
/// 时回到记录里的值。回包只动自己那一格，旧代次的结局永远盖不过更高代次。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct NoteSlot {
    /// 最近一次领出的代次（只增不减）
    gen: u64,
    /// 已发出、未回包的那一次（同键至多一个）
    wire: Option<(u64, String)>,
    /// 在途期间攒下的最新值（只留最后一个）
    queued: Option<(u64, String)>,
    /// 最近一次保存成功的值
    saved: Option<(u64, String)>,
}

impl NoteSlot {
    /// 显示值（见不变式）；`None` = 用记录里的。
    pub(super) fn shown(&self) -> Option<&str> {
        [&self.queued, &self.wire, &self.saved]
            .into_iter()
            .flatten()
            .max_by_key(|(gen, _)| *gen)
            .map(|(_, text)| text.as_str())
    }

    /// 该键最新的代次：「已保存 / 保存失败」提示与其自动收起只认它。
    pub(super) fn latest(&self) -> u64 {
        self.gen
    }
}

/// [`settle_note`] 的结果。
#[derive(Debug, PartialEq, Eq)]
pub(super) struct NoteSettled {
    /// 这次回包是不是该键最新一次保存的结局（只有它能改提示）
    pub(super) latest: bool,
    /// 紧接着要发出的 `(代次, 值)`：在途期间攒下的最新值
    pub(super) next: Option<(u64, String)>,
}

/// 记一次失焦保存：领新代次；同键没有在途请求时返回要立刻发出的 `(代次, 值)`，否则记作待发（顶掉更早的待发值）
/// 并返回 `None`。
pub(super) fn begin_note(slot: &mut NoteSlot, text: String) -> Option<(u64, String)> {
    slot.gen += 1;
    let job = (slot.gen, text);
    if slot.wire.is_some() {
        slot.queued = Some(job);
        return None;
    }
    slot.wire = Some(job.clone());
    Some(job)
}

/// 记一次回包：只动 `gen` 自己那一格（不是在途那一次的回包——不该出现——原样忽略）。成功且比已成功的新才记为
/// 已成功；失败只丢掉自己，显示值自然落回剩下的最高代次。有待发值时转为在途，交给调用方发出。
pub(super) fn settle_note(slot: &mut NoteSlot, gen: u64, ok: bool) -> NoteSettled {
    let text = match slot.wire.take() {
        Some((wire_gen, text)) if wire_gen == gen => text,
        other => {
            slot.wire = other;
            return NoteSettled {
                latest: false,
                next: None,
            };
        }
    };
    if ok
        && slot
            .saved
            .as_ref()
            .is_none_or(|(saved_gen, _)| *saved_gen < gen)
    {
        slot.saved = Some((gen, text));
    }
    let next = slot.queued.take();
    slot.wire.clone_from(&next);
    NoteSettled {
        latest: gen == slot.gen,
        next,
    }
}

/// 失焦保存的入口：记账、把显示值写进 [`PageStore::notes`]、提示「保存中」；返回要立刻发出的请求（见
/// [`begin_note`]）。
pub(super) fn note_begin(key: &str, text: String) -> Option<(u64, String)> {
    let (send, shown) = book(|b| {
        let slot = b.note_slots.entry(key.to_owned()).or_default();
        let send = begin_note(slot, text);
        (send, slot.shown().map(str::to_owned))
    });
    publish_note(key, shown);
    set_note_hint(key, NoteHint::Saving);
    send
}

/// 回包入口：记账并改显示值（见 [`settle_note`]）；提示由调用方按 [`NoteSettled::latest`] 定。
pub(super) fn note_settle(key: &str, gen: u64, ok: bool) -> NoteSettled {
    let Some((settled, shown)) = book(|b| {
        let slot = b.note_slots.get_mut(key)?;
        let settled = settle_note(slot, gen, ok);
        Some((settled, slot.shown().map(str::to_owned)))
    }) else {
        return NoteSettled {
            latest: false,
            next: None,
        };
    };
    publish_note(key, shown);
    settled
}

/// 该键最新的代次（没保存过为 0）。
pub(super) fn note_latest(key: &str) -> u64 {
    book(|b| b.note_slots.get(key).map_or(0, NoteSlot::latest))
}

/// 把显示值写进本会话的笔记表（`None` = 删键，回到记录里的值）。
fn publish_note(key: &str, shown: Option<String>) {
    sto(|s| {
        s.notes.update(|n| match shown {
            Some(text) => {
                n.insert(key.to_owned(), text);
            }
            None => {
                n.remove(key);
            }
        });
    });
}

/// 这一行笔记栏的保存提示（视图闭包里读即订阅）。
pub(super) fn note_hint(key: &str) -> NoteHint {
    sto(|s| {
        s.note_hint
            .with(|h| h.get(key).copied().unwrap_or_default())
    })
}

/// 改这一行的保存提示（`None` 即删键）。
pub(super) fn set_note_hint(key: &str, hint: NoteHint) {
    sto(|s| {
        s.note_hint.update(|h| {
            if hint == NoteHint::None {
                h.remove(key);
            } else {
                h.insert(key.to_owned(), hint);
            }
        });
    });
}

/// 「加载更早」拿回的一页：去掉本地已有的键，拼到最前（`paging.ts`）。
pub(super) fn prepend_older(cache: &[Row], page: Vec<Row>) -> Vec<Row> {
    let seen: HashSet<String> = cache.iter().map(|r| row_key(r)).collect();
    let mut out: Vec<Row> = page
        .into_iter()
        .filter(|r| !seen.contains(&row_key(r)))
        .collect();
    out.extend(cache.iter().cloned());
    out
}

/// 下一次退避间隔（翻倍，封顶 30 s）。
pub(super) fn next_delay(delay_ms: u64) -> u64 {
    (delay_ms * 2).min(RETRY_MAX_MS)
}

/* ───────────────────────── 战棋 / 结果口径的展示映射 ───────────────────────── */

/// 战棋类对局（`isBattlegroundsType`：`GT_BATTLEGROUNDS*` 全部变体）。
pub(super) fn is_bg_type(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|g| g.starts_with("GT_BATTLEGROUNDS"))
}

/// 战棋 Duo（`isBattlegroundsDuoType`）。
pub(super) fn is_duo_type(game_type: Option<&str>) -> bool {
    game_type.is_some_and(|g| g.contains("BATTLEGROUNDS_DUO"))
}

/// 已加载记录里有没有非战棋局（TS `renderChartsPending` 的
/// `recs.some((m) => !isBattlegroundsType(m.gameType))`；缺 gameType 的旧记录按非战棋算，同 TS）。
pub(super) fn has_constructed(rows: &[Row]) -> bool {
    rows.iter()
        .any(|r| !is_bg_type(r.record.game_type.as_deref()))
}

#[cfg(test)]
mod tests {
    use hm_contract::types::MatchRecord;

    use super::*;

    fn row(key: Option<&str>, source: Option<&str>, ts: i64) -> Row {
        Arc::new(MatchPageRow {
            record: MatchRecord {
                ts,
                source_key: source.map(str::to_owned),
                result: "WON".to_owned(),
                ..MatchRecord::default()
            },
            record_key: key.map(str::to_owned),
            ..MatchPageRow::default()
        })
    }

    #[test]
    fn filter_key_joins_ten_fields_and_scope() {
        let q = MatchQuery {
            game_type: "GT_RANKED".into(),
            note: "x".into(),
            ..MatchQuery::default()
        };
        let key = filter_key(&q, false);
        assert_eq!(key.split('\0').count(), 11);
        assert!(key.starts_with("GT_RANKED\0"));
        assert!(key.ends_with("\0active"));
        assert_ne!(key, filter_key(&q, true), "统计范围进键（D4）");
        assert_eq!(
            filter_key(&MatchQuery::default(), true),
            format!("{}all", "\0".repeat(10))
        );
    }

    #[test]
    fn query_fields_and_counters() {
        let mut q = MatchQuery::default();
        assert!(!q.any_active());
        q.set(QField::Result, "WON".into());
        assert!(q.any_active());
        assert_eq!(q.more_active_count(), 0, "结果在第一行");
        q.set(QField::Month, "2026-08".into());
        q.set(QField::OppName, "Bob".into());
        assert_eq!(q.more_active_count(), 2);
        assert_eq!(q.get(QField::Month), "2026-08");
    }

    #[test]
    fn options_keep_the_selected_value() {
        let base = vec!["A".to_owned(), "C".to_owned()];
        assert_eq!(options_keeping(&base, ""), base);
        assert_eq!(options_keeping(&base, "C"), base);
        assert_eq!(options_keeping(&base, "B"), vec!["A", "B", "C"]);
    }

    #[test]
    fn row_key_prefers_record_key() {
        assert_eq!(row_key(&row(Some("k1"), Some("s"), 5)), "k1");
        assert_eq!(row_key(&row(None, Some("s"), 5)), "source:s");
        assert_eq!(row_key(&row(None, None, 5)), "ts:5");
    }

    #[test]
    fn paging_guards_match_ts() {
        assert!(can_load_older(200, 500));
        assert!(!can_load_older(500, 500));
        assert!(!can_load_older(2000, 5000), "缓存到上限不再翻页");
        assert_eq!(
            total_from_page(0, 37),
            37,
            "total:0 不得低于本地条数（R-26）"
        );
        assert_eq!(total_from_page(900, 200), 900);
        assert_eq!(next_delay(1000), 2000);
        assert_eq!(next_delay(20_000), 30_000);
    }

    #[test]
    fn merge_refreshed_keeps_older_prefix_like_ts() {
        let key = |s: &&str| (*s).to_owned();
        let prev = ["a", "b", "c", "d"];
        // 新页 c d e（满页 3）：保住 a b
        assert_eq!(
            merge_refreshed(&prev, 4, &["c", "d", "e"], 5, 3, key),
            Some(vec!["a", "b", "c", "d", "e"])
        );
        // 新页不满一页 / 总数变少 / 无交集 / 交集在开头：整页替换
        assert_eq!(merge_refreshed(&prev, 4, &["d", "e"], 5, 3, key), None);
        assert_eq!(merge_refreshed(&prev, 4, &["c", "d", "e"], 3, 3, key), None);
        assert_eq!(merge_refreshed(&prev, 4, &["x", "y", "z"], 9, 3, key), None);
        assert_eq!(merge_refreshed(&prev, 4, &["a", "b", "c"], 9, 3, key), None);
        assert_eq!(merge_refreshed::<&str>(&[], 0, &["a"], 1, 1, key), None);
    }

    #[test]
    fn reuse_and_prepend_dedupe_by_key() {
        let a = row(Some("a"), None, 1);
        let b = row(Some("b"), None, 2);
        let b_same = row(Some("b"), None, 2);
        let b_changed = row(Some("b"), None, 3);
        let (kept, _) = reuse_unchanged(&[Arc::clone(&a), Arc::clone(&b)], vec![b_same], None);
        assert!(Arc::ptr_eq(&kept[0], &b), "内容相同沿用旧指针");
        let (swapped, deferred) =
            reuse_unchanged(&[Arc::clone(&b)], vec![Arc::clone(&b_changed)], None);
        assert!(Arc::ptr_eq(&swapped[0], &b_changed), "内容变了换新行");
        assert!(deferred.is_none());
        let merged = prepend_older(
            &[Arc::clone(&b)],
            vec![Arc::clone(&a), row(Some("b"), None, 2)],
        );
        let keys: Vec<String> = merged.iter().map(|r| row_key(r)).collect();
        assert_eq!(keys, vec!["a", "b"]);
    }

    /// NEW-hmui-b2-06：笔记编辑中的那一行内容变了也沿用旧指针（不重建、草稿不丢），新内容暂存；别的行照常换新。
    #[test]
    fn editing_row_keeps_old_pointer_and_defers_new_content() {
        let a = row(Some("a"), None, 1);
        let b = row(Some("b"), None, 2);
        let (a2, b2) = (row(Some("a"), None, 3), row(Some("b"), None, 4));
        let (rows, deferred) = reuse_unchanged(
            &[Arc::clone(&a), Arc::clone(&b)],
            vec![Arc::clone(&a2), Arc::clone(&b2)],
            Some("b"),
        );
        assert!(Arc::ptr_eq(&rows[0], &a2), "别的行内容变了照常换新");
        assert!(Arc::ptr_eq(&rows[1], &b), "编辑中的行沿用旧指针");
        assert!(deferred.is_some_and(|d| Arc::ptr_eq(&d, &b2)), "新内容暂存");
        let (rows, deferred) =
            reuse_unchanged(&[Arc::clone(&b)], vec![row(Some("b"), None, 2)], Some("b"));
        assert!(Arc::ptr_eq(&rows[0], &b));
        assert!(deferred.is_none(), "内容没变无需暂存");
    }

    #[test]
    fn has_constructed_ignores_battlegrounds_rows() {
        let typed = |gt: Option<&str>| {
            Arc::new(MatchPageRow {
                record: MatchRecord {
                    game_type: gt.map(str::to_owned),
                    ..MatchRecord::default()
                },
                ..MatchPageRow::default()
            })
        };
        // 还没有记录（首页在途 / 拉取失败且无缓存）：没有非战棋局
        assert!(!has_constructed(&[]));
        // 只有战棋（含 Duo）：没有
        assert!(!has_constructed(&[
            typed(Some("GT_BATTLEGROUNDS")),
            typed(Some("GT_BATTLEGROUNDS_DUO_FRIENDLY")),
        ]));
        // 夹一局构筑就算有
        assert!(has_constructed(&[
            typed(Some("GT_BATTLEGROUNDS")),
            typed(Some("GT_RANKED")),
        ]));
        // 缺 gameType 的旧记录按非战棋算（TS isBattlegroundsType(undefined) = false）
        assert!(has_constructed(&[typed(None)]));
    }

    #[test]
    fn game_type_classes() {
        assert!(is_bg_type(Some("GT_BATTLEGROUNDS_DUO_FRIENDLY")));
        assert!(!is_bg_type(Some("GT_RANKED")));
        assert!(!is_bg_type(None));
        assert!(is_duo_type(Some("GT_BATTLEGROUNDS_DUO")));
        assert!(!is_duo_type(Some("GT_BATTLEGROUNDS")));
    }
}
