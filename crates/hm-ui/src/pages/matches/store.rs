//! 战绩页的页内状态与纯函数（对照 `appMatches/state.ts` 的 `st`、`filters.ts` 的筛选键、
//! `src/shared/matches.ts` 的分页 / 合并 / 记录键口径）。
//!
//! 状态分两份：
//!
//! - [`PageStore`]：界面要订阅的部分，字段一律是 `ArcRwSignal`（不挂在页面的响应式 Owner 上，壳切走本页
//!   销毁组件后照样活着，异步回包随时可写）；页面经 [`sto`] 访问，[`MatchesCtx`] 的五个信号也包同一份；
//! - [`Book`]：请求编排的记账（序号、在途键、退避间隔、计时器），不进界面，`RefCell` 里读写，借用绝不跨
//!   `await`、也不在借用期间写信号。

use crate::app::MainMatchSummary as MatchSummary;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use hm_contract::ipc::{ArchiveSummaryReply, MatchDetailReply, MatchPageRow};
use hm_contract::types::{MatchReplayVM, MatchSummaryFacets};
use leptos::prelude::*;
use serde::Serialize;

use super::{MatchQuery, MatchesCtx};

/// 一行战绩（`get-match-page` 的元素；`Arc` 让列表重排 / 合并只拷指针）。
pub(super) type Row = Arc<MatchPageRow>;
/// 已加载的记录：按当前查询的稳定顺序保存，最高展示优先级在末尾；展示时倒过来。
pub(super) type Rows = Arc<Vec<Row>>;
pub(super) type DetailRow = Arc<MatchDetailReply>;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Detail {
    Loading { gen: u64 },
    Ready(DetailRow),
    Error,
}

/// 每次向宿主请求的条数（`MATCH_PAGE_SIZE`，D-10）。
pub(super) const PAGE_SIZE: usize = 200;
/// 「加载更早」每次放宽的本地显示上限（`MATCH_DISPLAY_STEP`）。
pub(super) const DISPLAY_STEP: usize = 200;
/// 渲染层缓存上限（`MATCH_CACHE_MAX` = 活动集上限 2000）：到了就不再向后翻页。
pub(super) const CACHE_MAX: usize = 2000;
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
    /// 在途；`gen` 是这次打开的代次（[`BoardCache::open`] 发号），回包只认同代次（审阅 A06）
    Loading { gen: u64 },
    Ready {
        vm: Arc<MatchReplayVM>,
        index: usize,
    },
    /// 错误码（`notfound` / `corrupt` / `busy` / 其余一律「读取失败」）
    Error(String),
}

/// 复盘 VM 缓存的软上限（审阅 A07）：一份 VM 带整局逐回合快照（双方场面 / 本回合打出 / 战棋阵容）与文字战报，
/// 长局可到数百 KB；4 份够「来回对照最近几局」，超了先淘汰最久未用且没展开的行。
pub(super) const BOARD_CACHE_CAP: usize = 4;
/// 硬上限（审阅 A07 复核）：展开很多行时软上限护不住，超过它连展开中的也按最久未用淘汰，只豁免正在播放 /
/// 方向键焦点 / 刚打开的那一格；被淘汰的复盘区收起，再点即重新加载（代次保证旧回包不串）。
pub(super) const BOARD_CACHE_HARD_CAP: usize = 8;

/// 回收 [`BoardCache`] 时的保护名单。
#[derive(Debug, Default)]
pub(super) struct BoardGuard {
    /// 展开中的行：只在软上限 [`BOARD_CACHE_CAP`] 内受保护
    pub(super) expanded: HashSet<String>,
    /// 正在自动播放 / 方向键焦点的行：硬上限 [`BOARD_CACHE_HARD_CAP`] 也不淘汰
    pub(super) pinned: Vec<String>,
}

impl BoardGuard {
    fn pinned(&self, key: &str) -> bool {
        self.pinned.iter().any(|p| p == key)
    }
}

/// 逐回合复盘区的页内缓存：战绩键 → [`Board`]，在即「复盘区开着」。
///
/// - `next_gen` 是打开代次的单调计数，随底账活整个会话（组件重建、清空都不归零）：收起再开时新请求的代次总比
///   在途旧请求大，旧回包（失败或成功）都落不进新槽位，也不会把已选回合重置回第 0 个（审阅 A06）；
/// - `order` 是访问序（越靠后越新）：折叠行不立刻删 VM（重开仍停在原回合），交给软 / 硬上限按最久未用回收；
///   行刷新后不在当前记录里的键删掉（审阅 A07）；
/// - `source` 是缓存对应的界面语言和卡库修订号：任一变化就整体作废，在途回包随槽位一起作废。
#[derive(Clone, Debug, Default)]
pub(super) struct BoardCache {
    slots: HashMap<String, Board>,
    order: Vec<String>,
    next_gen: u64,
    source: Option<(String, u64)>,
}

impl BoardCache {
    pub(super) fn get(&self, key: &str) -> Option<&Board> {
        self.slots.get(key)
    }

    pub(super) fn contains_key(&self, key: &str) -> bool {
        self.slots.contains_key(key)
    }

    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.slots.len()
    }

    /// 取一格来改（换回合）：同时记为最近使用。
    pub(super) fn get_mut(&mut self, key: &str) -> Option<&mut Board> {
        if self.slots.contains_key(key) {
            self.touch(key);
        }
        self.slots.get_mut(key)
    }

    fn touch(&mut self, key: &str) {
        self.order.retain(|k| k != key);
        self.order.push(key.to_owned());
    }

    /// 打开一格：发新代次并占位 `Loading`、记为最近使用，再按上限回收（刚打开的这格不动）；返回代次。
    pub(super) fn open(&mut self, key: &str, guard: &BoardGuard) -> u64 {
        self.next_gen += 1;
        let gen = self.next_gen;
        self.slots.insert(key.to_owned(), Board::Loading { gen });
        self.touch(key);
        self.trim_by(
            |k| k == key || guard.expanded.contains(k) || guard.pinned(k),
            |k| k == key || guard.pinned(k),
        );
        gen
    }

    /// 收起：删格（在途回包随之作废）；返回原先开着没有。
    pub(super) fn remove(&mut self, key: &str) -> bool {
        self.order.retain(|k| k != key);
        self.slots.remove(key).is_some()
    }

    /// 回包落值：只在槽位仍是这次打开的 `Loading { gen }` 时写入；返回写了没有。
    pub(super) fn land(&mut self, key: &str, gen: u64, next: Board) -> bool {
        let Some(slot) = self.slots.get_mut(key) else {
            return false;
        };
        if !matches!(*slot, Board::Loading { gen: g } if g == gen) {
            return false;
        }
        *slot = next;
        true
    }

    /// 按上限回收：先把最久未用、没展开也没钉住的淘汰到软上限内；仍超硬上限就连展开中的也按最久未用淘汰，
    /// 只豁免钉住的。返回删了没有。
    pub(super) fn trim(&mut self, guard: &BoardGuard) -> bool {
        self.trim_by(
            |k| guard.expanded.contains(k) || guard.pinned(k),
            |k| guard.pinned(k),
        )
    }

    fn trim_by(&mut self, soft: impl Fn(&str) -> bool, hard: impl Fn(&str) -> bool) -> bool {
        let a = self.evict_lru(BOARD_CACHE_CAP, soft);
        let b = self.evict_lru(BOARD_CACHE_HARD_CAP, hard);
        a || b
    }

    fn evict_lru(&mut self, cap: usize, protect: impl Fn(&str) -> bool) -> bool {
        let mut removed = false;
        while self.slots.len() > cap {
            let Some(pos) = self.order.iter().position(|k| !protect(k)) else {
                break;
            };
            let key = self.order.remove(pos);
            self.slots.remove(&key);
            removed = true;
        }
        removed
    }

    /// 行刷新后只留当前记录里的键（数据清空 / 换了一代数据时在途回包随槽位作废）；返回删了没有。
    pub(super) fn retain_rows(&mut self, rows: &[Row]) -> bool {
        if self.slots.is_empty() {
            return false;
        }
        let live: HashSet<String> = rows.iter().map(|r| row_key(r)).collect();
        let before = self.slots.len();
        self.slots.retain(|k, _| live.contains(k));
        self.order.retain(|k| live.contains(k));
        self.slots.len() != before
    }

    /// 对齐界面语言与卡库修订号：变化就清空全部格（代次不归零）；返回删了格没有。第一次只记下。
    pub(super) fn sync_source(&mut self, lang: &str, cards_revision: u64) -> bool {
        if self
            .source
            .as_ref()
            .is_some_and(|(l, r)| l == lang && *r == cards_revision)
        {
            return false;
        }
        let switched = self
            .source
            .replace((lang.to_owned(), cards_revision))
            .is_some();
        if !switched || self.slots.is_empty() {
            return false;
        }
        self.slots.clear();
        self.order.clear();
        true
    }
}

/// 界面订阅的页内状态（对照 TS `st` 中进渲染的部分 + 各分节模块的小状态）。
pub(super) struct PageStore {
    /// 列显隐是本窗口的视图偏好，不改变筛选、统计或导出。
    pub(super) hidden_columns: ArcRwSignal<u8>,
    /* 筛选与统计范围；文本框的未提交草稿单独放 */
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
    pub(super) board: ArcRwSignal<BoardCache>,
    pub(super) details: ArcRwSignal<HashMap<String, Detail>>,
    /// 未失焦的文字独立于明细请求，刷新或重挂载不会丢失草稿。
    pub(super) note_drafts: ArcRwSignal<HashMap<String, String>>,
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
            hidden_columns: ArcRwSignal::new(0),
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
            board: ArcRwSignal::new(BoardCache::default()),
            details: ArcRwSignal::new(HashMap::new()),
            note_drafts: ArcRwSignal::new(HashMap::new()),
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
    pub(super) last_streamer: Option<bool>,
    pub(super) cache_streamer: Option<bool>,
    /// 当前缓存对应的（主播模式|筛选键）；换范围必须重新获取快照。
    pub(super) cache_scope: Option<String>,
    pub(super) fetch_seq: u64,
    pub(super) in_flight: Option<String>,
    pub(super) retry_delay_ms: u64,
    pub(super) retry_timer: Option<crate::timers::Timer>,
    /// 本页不可见期间攒下的刷新（IR2-H-05）
    pub(super) stale: bool,
    /// 已知的最新持久化修订；在途合并只提高目标，不以迟到帧倒退游标。
    pub(super) target_rev: u64,
    pub(super) applied_rev: Option<u64>,
    pub(super) detail_gen: u64,
    pub(super) detail_dirty: HashSet<String>,
    pub(super) summary_seq: u64,
    pub(super) summary_pending: bool,
    pub(super) summary_in_flight: Option<String>,
    pub(super) summary_failed_key: String,
    pub(super) summary_retry_delay_ms: u64,
    pub(super) summary_retry_timer: Option<crate::timers::Timer>,
    /// 归档概览已拉取（或在途）的战绩版本号
    pub(super) archive_rev: Option<u64>,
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
            last_streamer: None,
            cache_streamer: None,
            cache_scope: None,
            fetch_seq: 0,
            in_flight: None,
            retry_delay_ms: RETRY_BASE_MS,
            retry_timer: None,
            stale: false,
            target_rev: 0,
            applied_rev: None,
            detail_gen: 0,
            detail_dirty: HashSet::new(),
            summary_seq: 0,
            summary_pending: false,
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

/// 筛选控件。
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
    RankTier,
    OppName,
    Note,
}

impl QField {
    /// 展开后的筛选（「更多筛选 · n」只数这一组）。
    pub(super) const MORE: [QField; 7] = [
        QField::FormatType,
        QField::Month,
        QField::CoinPlay,
        QField::Duration,
        QField::RankTier,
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
            QField::RankTier => &self.rank_tier,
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
            QField::RankTier => &mut self.rank_tier,
            QField::OppName => &mut self.opp_name,
            QField::Note => &mut self.note,
        };
        *slot = value;
    }

    /// 筛选控件里有没有值（`anyFilterActive`：空态该显示哪一份）。
    pub(super) fn any_active(&self) -> bool {
        [
            &self.game_type,
            &self.my_class,
            &self.result,
            &self.opp_name,
            &self.format_type,
            &self.month,
            &self.opp_class,
            &self.note,
            &self.coin_play,
            &self.duration,
            &self.rank_tier,
        ]
        .iter()
        .any(|s| !s.is_empty())
    }

    /// 第二行已激活的筛选数（`moreFilterActiveCount`）。
    pub(super) fn more_active_count(&self) -> usize {
        QField::MORE
            .iter()
            .filter(|f| !self.get(**f).is_empty())
            .count()
    }
}

/// 筛选键与统计范围，`\0` 分隔。
pub(super) fn filter_key(q: &MatchQuery, include_archived: bool) -> String {
    let scope = if include_archived { "all" } else { "active" };
    let mut key = [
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
        q.rank_tier.as_str(),
        scope,
    ]
    .join("\0");
    if !q.sort.is_default() {
        key.push('\0');
        key.push_str(q.sort.as_str());
    }
    key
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

/// 宿主提供稳定且非空的持久化记录键。
pub(super) fn row_key(row: &MatchPageRow) -> String {
    row.record_key.clone()
}

/// 还能不能向后翻页（`matchesCanLoadOlder`）：宿主还有更早记录，且本地缓存未达上限。
pub(super) fn can_load_older(cache_len: usize, total: i64) -> bool {
    (cache_len as i64) < total && cache_len < CACHE_MAX
}

/// 分页 total 兜底（`matchesTotalFromPage`）：不得低于本地已知条数，否则「加载更早」永久隐藏。
pub(super) fn total_from_page(page_total: i64, known_len: usize) -> i64 {
    page_total.max(known_len as i64)
}

/// 同一修订窗口内先删除脏键，再合入当前筛选仍命中的行；reset 完整替换窗口。
pub(super) fn merge_page(
    old: &[Row],
    fresh: Vec<Row>,
    removed: &[String],
    reset: bool,
    sort: hm_contract::match_sort::MatchSort,
) -> Vec<Row> {
    let mut rows: HashMap<String, Row> = if reset {
        HashMap::new()
    } else {
        old.iter()
            .filter(|r| !removed.contains(&r.record_key))
            .map(|r| (row_key(r), r.clone()))
            .collect()
    };
    rows.extend(fresh.into_iter().map(|r| (row_key(&r), r)));
    let mut rows: Vec<Row> = rows.into_values().collect();
    // HashMap 已按 record_key 去重，compare 最后按同一唯一键破同值，无须稳定排序。
    rows.sort_unstable_by(|a, b| {
        fn key(r: &Row) -> hm_contract::match_sort::MatchSortKey<'_> {
            hm_contract::match_sort::MatchSortKey {
                ts: r.ts,
                duration: r.duration_sec,
                turns: r.turns,
                key: &r.record_key,
            }
        }
        sort.compare(key(a), key(b))
    });
    if rows.len() > CACHE_MAX {
        rows.drain(..rows.len() - CACHE_MAX);
    }
    rows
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

/// 服务端明细已反映本会话成功保存的值后，释放乐观覆盖，后续外部修订可正常显示。
pub(super) fn acknowledge_note(key: &str, text: &str) {
    let acknowledged = book(|b| {
        let Some(slot) = b.note_slots.get_mut(key) else {
            return false;
        };
        if slot.wire.is_none() && slot.queued.is_none() && slot.shown() == Some(text) {
            slot.saved = None;
            true
        } else {
            false
        }
    });
    if acknowledged {
        sto(|s| {
            s.notes.update(|notes| {
                notes.remove(key);
            })
        });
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
    rows.iter().any(|r| !is_bg_type(r.game_type.as_deref()))
}

#[cfg(test)]
mod tests {

    use super::*;

    fn row(key: Option<&str>, source: Option<&str>, ts: i64) -> Row {
        Arc::new(MatchPageRow {
            ts,
            result: "WON".to_owned(),
            record_key: key.map(str::to_owned).unwrap_or_else(|| {
                source
                    .map(|v| format!("source:{v}"))
                    .unwrap_or_else(|| format!("ts:{ts}"))
            }),
            ..MatchPageRow::default()
        })
    }

    #[test]
    fn filter_key_includes_all_fields_and_scope() {
        let q = MatchQuery {
            game_type: "GT_RANKED".into(),
            note: "x".into(),
            ..MatchQuery::default()
        };
        let key = filter_key(&q, false);
        assert_eq!(key.split('\0').count(), 12);
        assert!(key.starts_with("GT_RANKED\0"));
        assert!(key.ends_with("\0active"));
        assert_ne!(key, filter_key(&q, true), "统计范围进键（D4）");
        assert_eq!(
            filter_key(&MatchQuery::default(), true),
            format!("{}all", "\0".repeat(11))
        );
        let ranked = MatchQuery {
            rank_tier: "diamond".into(),
            ..q
        };
        assert_ne!(
            key,
            filter_key(&ranked, false),
            "段位筛选不能复用其它段位的缓存"
        );
        let ordered = MatchQuery {
            sort: hm_contract::match_sort::MatchSort::Oldest,
            ..MatchQuery::default()
        };
        assert!(!ordered.any_active(), "排序不是筛选条件");
        assert_ne!(
            filter_key(&ordered, false),
            filter_key(&MatchQuery::default(), false)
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
        q.set(QField::RankTier, "diamond".into());
        assert_eq!(q.more_active_count(), 3);
        assert_eq!(q.get(QField::RankTier), "diamond");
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
    fn merge_page_updates_old_rows_and_reset_drops_prefix() {
        let old = vec![row(Some("a"), None, 1), row(Some("b"), None, 2)];
        let rows = merge_page(
            &old,
            vec![row(Some("a"), None, 3)],
            &["a".into(), "b".into()],
            false,
            Default::default(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].record_key, "a");
        assert_eq!(rows[0].ts, 3);
        let rows = merge_page(
            &old,
            vec![row(Some("c"), None, 4)],
            &[],
            true,
            Default::default(),
        );
        assert_eq!(
            rows.iter()
                .map(|r| r.record_key.as_str())
                .collect::<Vec<_>>(),
            vec!["c"]
        );
    }

    /// 键先由 HashMap 去重；六种排序都以 record_key 破同值，换非稳定排序仍与旧排列逐项一致。
    #[test]
    fn merge_page_matches_stable_order_for_all_modes() {
        use hm_contract::match_sort::{MatchSort, MatchSortKey};

        fn scored(key: &str, ts: i64, duration: i64, turns: i64) -> Row {
            let mut r = row(Some(key), None, ts);
            let fields = Arc::make_mut(&mut r);
            fields.duration_sec = duration;
            fields.turns = turns;
            r
        }
        fn key(r: &Row) -> MatchSortKey<'_> {
            MatchSortKey {
                ts: r.ts,
                duration: r.duration_sec,
                turns: r.turns,
                key: &r.record_key,
            }
        }
        fn stable(mut rows: Vec<Row>, sort: MatchSort) -> Vec<Row> {
            rows.sort_by(|a, b| sort.compare(key(a), key(b)));
            rows
        }

        let kept = scored("kept", 3, 15, 4);
        let old = vec![
            Arc::clone(&kept),
            scored("removed", 5, 90, 2),
            scored("replace", -9, 7, 1),
        ];
        let fresh = vec![
            scored("tie-z", 8, 30, 6),
            scored("replace", 9, 60, 5),
            scored("tie-a", 8, 30, 6),
            scored("zero-duration", 8, 0, 6),
            scored("negative-duration", 8, -1, 6),
            scored("min-time", i64::MIN, 30, 6),
            scored("max-time", i64::MAX, 30, 6),
        ];
        for sort in MatchSort::ALL {
            for reset in [false, true] {
                let mut expected = fresh.clone();
                if !reset {
                    expected.push(Arc::clone(&kept));
                }
                let got = merge_page(&old, fresh.clone(), &["removed".into()], reset, sort);
                assert_eq!(got, stable(expected, sort), "{sort:?}, reset={reset}");
                let unique: HashSet<_> = got.iter().map(|r| r.record_key.as_str()).collect();
                assert_eq!(unique.len(), got.len(), "old/fresh 同键只留新行");
                assert_eq!(
                    got.iter()
                        .find(|r| r.record_key == "replace")
                        .expect("覆盖后的记录仍在")
                        .ts,
                    9
                );
            }
            // 恰好到上限不能丢行；多一行时保留排序后的最高优先级 2000 行。
            for count in [CACHE_MAX, CACHE_MAX + 1] {
                let rows: Vec<Row> = (0..count)
                    .rev()
                    .map(|i| {
                        scored(
                            &format!("cache-{i:04}"),
                            (i % 11) as i64,
                            (i % 5) as i64 - 2,
                            (i % 7) as i64,
                        )
                    })
                    .collect();
                let expected = stable(rows.clone(), sort);
                let got = merge_page(&[], rows, &[], true, sort);
                assert_eq!(got.len(), CACHE_MAX, "{sort:?}, count={count}");
                assert_eq!(
                    got,
                    expected[count - CACHE_MAX..],
                    "{sort:?}, count={count}"
                );
            }
        }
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
        let merged = merge_page(
            &[Arc::clone(&b)],
            vec![Arc::clone(&a), row(Some("b"), None, 2)],
            &[],
            false,
            Default::default(),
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
                game_type: gt.map(str::to_owned),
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

    fn ready() -> Board {
        Board::Ready {
            vm: Arc::new(MatchReplayVM::default()),
            index: 0,
        }
    }

    fn guard(expanded: &[&str], pinned: &[&str]) -> BoardGuard {
        BoardGuard {
            expanded: expanded.iter().map(|k| (*k).to_owned()).collect(),
            pinned: pinned.iter().map(|k| (*k).to_owned()).collect(),
        }
    }

    #[test]
    fn board_lru_evicts_oldest_collapsed_first_a07() {
        let none = BoardGuard::default();
        let mut cache = BoardCache::default();
        for k in ["a", "b", "c", "d"] {
            cache.open(k, &none);
        }
        assert_eq!(cache.len(), BOARD_CACHE_CAP);
        // a 最久未用但仍展开：淘汰下一个没展开的 b
        let a_open = guard(&["a"], &[]);
        cache.open("e", &a_open);
        assert_eq!(cache.len(), BOARD_CACHE_CAP);
        assert!(cache.contains_key("a"), "展开中的在软上限内不淘汰");
        assert!(!cache.contains_key("b"), "最久未用且没展开的先走");
        // 换回合算一次使用：c 记为最新，再开 f 时淘汰 d
        assert!(cache.get_mut("c").is_some());
        cache.open("f", &a_open);
        assert!(!cache.contains_key("d"));
        for k in ["a", "c", "e", "f"] {
            assert!(cache.contains_key(k), "{k}");
        }
    }

    #[test]
    fn board_collapse_keeps_turn_until_over_cap_a07() {
        let mut cache = BoardCache::default();
        let gen = cache.open("a", &guard(&["a"], &[]));
        assert!(cache.land("a", gen, ready()));
        if let Some(Board::Ready { index, .. }) = cache.get_mut("a") {
            *index = 2;
        }
        // 折叠（a 不再展开）后按上限回收：没超软上限，VM 与所在回合都留着
        assert!(!cache.trim(&BoardGuard::default()));
        assert!(matches!(
            cache.get("a"),
            Some(Board::Ready { index: 2, .. })
        ));
    }

    #[test]
    fn board_hard_cap_evicts_expanded_but_keeps_playing_a07() {
        let keys: Vec<String> = (0..10).map(|i| format!("k{i}")).collect();
        let all: Vec<&str> = keys.iter().map(String::as_str).collect();
        // 十行全展开、复盘全开着；k0 正在播放（也是最久未用的那条）
        let expanded = guard(&all, &["k0"]);
        let mut cache = BoardCache::default();
        let mut gens = Vec::new();
        for k in &all {
            gens.push(cache.open(k, &expanded));
            assert!(cache.len() <= BOARD_CACHE_HARD_CAP, "任何时刻都不超硬上限");
        }
        assert_eq!(cache.len(), BOARD_CACHE_HARD_CAP);
        assert!(cache.contains_key("k0"), "正在播放的那条保留");
        assert!(cache.contains_key("k9"), "刚打开的那条保留");
        assert!(
            !cache.contains_key("k1") && !cache.contains_key("k2"),
            "超硬上限时展开中的也按最久未用淘汰"
        );
        // 被淘汰的展开项：旧回包落不进，再点重新加载用新代次
        assert!(!cache.land("k1", gens[1], ready()));
        let again = cache.open("k1", &expanded);
        assert!(again > gens[9]);
        assert!(cache.land("k1", again, ready()));
        assert!(cache.contains_key("k0"));
        assert_eq!(cache.len(), BOARD_CACHE_HARD_CAP);
        // 全部折叠后回收到软上限，播放中的仍在
        assert!(cache.trim(&guard(&[], &["k0"])));
        assert_eq!(cache.len(), BOARD_CACHE_CAP);
        assert!(cache.contains_key("k0"));
    }

    #[test]
    fn board_source_switch_clears_and_keeps_gen_a07() {
        let none = BoardGuard::default();
        let mut cache = BoardCache::default();
        assert!(!cache.sync_source("zh-CN", 1), "第一次只记下");
        let g1 = cache.open("a", &none);
        assert!(!cache.sync_source("zh-CN", 1));
        assert!(cache.contains_key("a"));
        assert!(cache.sync_source("en-US", 1), "换语言清空");
        assert_eq!(cache.len(), 0);
        let g2 = cache.open("a", &none);
        assert!(g2 > g1, "清空不让代次归零");
        assert!(!cache.land("a", g1, ready()), "换语言前在途的旧回包不落");
        assert!(cache.land("a", g2, ready()));
        assert!(!cache.sync_source("en-US", 1));
        assert!(cache.contains_key("a"));
        assert!(cache.sync_source("en-US", 2), "同语言卡库换新也清空");
        let g3 = cache.open("a", &none);
        assert!(g3 > g2);
        assert!(
            !cache.land("a", g2, ready()),
            "旧卡库的在途回包不能污染新槽"
        );
        assert!(cache.land("a", g3, ready()));
    }

    #[test]
    fn board_retain_rows_drops_keys_outside_rows_a07() {
        let none = BoardGuard::default();
        let rows = vec![row(Some("r1"), None, 1), row(None, Some("s2"), 2)];
        let mut cache = BoardCache::default();
        cache.open("r1", &none);
        cache.open("source:s2", &none);
        let g3 = cache.open("r3", &none);
        assert!(cache.retain_rows(&rows));
        assert!(cache.contains_key("r1") && cache.contains_key("source:s2"));
        assert!(!cache.contains_key("r3"), "行集合收缩：多余键删掉");
        assert!(!cache.land("r3", g3, ready()), "删掉的键在途回包作废");
        assert!(!cache.retain_rows(&rows), "没删就不通知");
        // 数据清空：行集合为空，全部作废
        assert!(cache.retain_rows(&[]));
        assert_eq!(cache.len(), 0);
    }
}
