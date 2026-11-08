//! 卡组页（M-03 `pages::deck`）与卡组库页（M-04 `pages::decklib`）共用的分析 / 战绩统计缓存（TS `appDeckLib.ts`
//! 的模块级 `deckAnalysisCache` / `deckStatsByCode` / `deckStatsRevOf` / `deckStatsFailed` / `deckStatsInflight` /
//! `deckStatsStoreRev`：两页读写同一份，卡组页经 `hasDeckAnalysis` / `ensureDeckStats` 取用）。
//!
//! 此前两页各有一份 `thread_local`（r9 w2-ui-decklib 报告登记的缺口）：两页之间切换各多发一次 `get-deck-stats` /
//! `analyze-deck`，分析键的卡库代次口径也不一样（卡组页按 `Debug` 写状态）。收成这一份（r10-gaps-b）：
//!
//! - **账本**：[`StatsBook`] / [`AnalysisBook`] 是纯结构（不碰 DOM、不建信号，原生单测），放进本模块的
//!   `thread_local`（[`DeckCache`]）——与 TS 模块级变量同寿命，壳切页卸掉页面组件后照样在；
//! - **变更通知**：两本账各一个修订号（`ArcRwSignal<u64>`：不挂任何页面 Owner，切页后的异步回包照样能写；同
//!   `pages::matches::store` 的写法）。视图读账前 [`track`] 即订阅，写账后 [`touch`]——哪一页挂着就刷新哪一页，
//!   一页发出的请求在另一页回来也照样补渲染；
//! - **取数**：[`ensure_stats`]（一批卡组按需补取，IR2-H-02）与 [`fetch_analysis`]（一次 `analyze-deck`）两页共用：
//!   同一套在途去重、失败记忆与 `bridge::report_error`。统计在途时修订前进，旧回包落账后就地按当前修订再取
//!   （A05，在途按代次认领，见 [`StatsBook`]）；两页挂载时各调一次 [`hold_stats`]，没有页挂着就不追平。
//!
//! 键：统计 `卡组码\0卡组名`（U8）；分析 `卡库代次|卡组码`（D1-16；代次 = 状态线上字面量:语言:张数:build，同 TS
//! `analysisKey`）。借用账本（[`with_cache`] / [`with_cache_mut`]）期间不要 `await`、不要 [`touch`]。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use hm_contract::ipc::{DeckStatsBatchQuery, IpcReply};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;

use crate::app::{MainDeckAnalysis as DeckAnalysis, MainDeckStats as DeckStats};
use crate::bridge;

/// 分析缓存上限（TS `DECK_ANALYSIS_CACHE_MAX`，R-10 有界、按插入序淘汰）。
pub(crate) const ANALYSIS_CACHE_MAX: usize = 128;

/// 离页统计（含失败记忆）最多保留 128 个键；当前点名及在途键另行保留，不受此上限裁剪。
const STATS_IDLE_MAX: usize = 128;

/* ───────────────────────── 战绩统计（IR2-H-02 / U8） ───────────────────────── */

/// 统计缓存的键：`卡组码\0卡组名`（统计口径是「同名 ∪ 同牌表」，名字不同即另一套统计，U8）。
pub(crate) fn stats_key(code: &str, name: &str) -> String {
    format!("{code}\u{0}{name}")
}

/// 每套卡组的战绩统计（TS `deckStatsByCode` / `deckStatsRevOf` / `deckStatsFailed` / `deckStatsInflight` /
/// `deckStatsStoreRev`）。
///
/// 在途按键记 [`Flight`]（审阅 A05）：统计在途时 matchesRevision 前进，补取的 `claim` 照旧被在途拒绝（每键至多一条
/// 在途），旧修订的回包落账后由 [`fetch_stats_batch`] 就地按当前修订再取一次——不靠页面 effect 重跑（卡组库的补取只订阅
/// 列表与修订号、卡组页只订阅帧，统计回包本身不会让它们再调 [`ensure_stats`]）。
#[derive(Debug)]
pub(crate) struct StatsBook {
    /// 键 → (统计, 取到时的 matchesRevision)
    entries: HashMap<String, (DeckStats, i64)>,
    /// 失败的键：同一修订内不再自动重发（「统计失败」+ 重试）
    failed: HashSet<String>,
    /// 按退为离页缓存的顺序淘汰；只包含有统计或失败记忆、且不在 wanted / inflight 中的键。
    idle: Vec<String>,
    /// 键 → 在途请求（每键至多一条）
    inflight: HashMap<String, Flight>,
    /// 最近发出的在途代次（单调递增；账在 `thread_local` 里，切页重建组件不清零）
    last_gen: u64,
    /// 上次核对时的 matchesRevision（`-1` = 还没核对过）
    store_rev: i64,
    /// 当前挂着的页最近一次补取点名的键：追平只追这些（卡组删了 / 页卸了就不追，A05）
    wanted: HashSet<String>,
    /// 当前点名的页的挂载代次（`0` = 没有页挂着，[`StatsBook::hold`] / [`StatsBook::release`]）
    holder: u64,
    last_holder: u64,
}

impl Default for StatsBook {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            failed: HashSet::new(),
            idle: Vec::new(),
            inflight: HashMap::new(),
            last_gen: 0,
            store_rev: -1,
            wanted: HashSet::new(),
            holder: 0,
            last_holder: 0,
        }
    }
}

/// 一条在途的 `get-deck-stats`（A05）：回包凭 `gen` 认领（对不上的重复 / 迟到回包整包丢弃），`rev` 是发请求时的
/// matchesRevision。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Flight {
    pub(crate) gen: u64,
    pub(crate) rev: i64,
}

/// 回包落账的结果（[`StatsBook::settle_ok`] / [`StatsBook::settle_err`]）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    /// 账面变了：调用方 [`touch`]（数字没变不触发重建，IR2-H-02）
    pub(crate) changed: bool,
    /// 就地追平（A05）：回包属于旧修订、当前挂着的页仍点名这一键时，已按当前修订登记好的下一条在途
    pub(crate) next: Option<Flight>,
}

/// 一套卡组统计的当前形态（卡组库 `fillDeckRecord` 的三态输入；卡组页只认 `Ready`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum StatsView<'a> {
    Failed,
    /// 还没有值（在途或尚未发起）
    Loading,
    /// 有值（可能是旧修订的值：版本号变了只作废失败记忆、旧值照显，IR2-H-02）
    Ready(&'a DeckStats),
}

impl StatsBook {
    /// matchesRevision 变了只作废失败记忆，已有的数字留作旧值（IR2-H-02）；返回是否清掉了失败记忆。
    pub(crate) fn sync_rev(&mut self, rev: i64) -> bool {
        if self.store_rev == rev {
            return false;
        }
        self.store_rev = rev;
        self.clear_failures()
    }

    /// 记下本次补取点名的键（整表替换：卡组库传整张列表，删掉的卡组随下一次重载落选，卡组页传当前卡组）。
    pub(crate) fn want(&mut self, keys: impl IntoIterator<Item = String>) {
        let previous = std::mem::replace(&mut self.wanted, keys.into_iter().collect());
        self.idle.retain(|key| !self.wanted.contains(key));
        for key in previous {
            self.retire(&key);
        }
    }

    /// 只回收离页且已落账的键。在途回包仍凭原代次认领；当前整页即使超过上限也保留，避免统计被淘汰后
    /// 一直显示 Loading（补取 effect 不订阅回包）。每条当前页回包仅检查成员关系，不扫描整张缓存。
    fn retire(&mut self, key: &str) {
        if self.wanted.contains(key)
            || self.inflight.contains_key(key)
            || (!self.entries.contains_key(key) && !self.failed.contains(key))
        {
            return;
        }
        self.idle.retain(|k| k != key);
        self.idle.push(key.to_owned());
        if self.idle.len() > STATS_IDLE_MAX {
            let oldest = self.idle.remove(0);
            self.entries.remove(&oldest);
            self.failed.remove(&oldest);
        }
    }

    /// 页挂载：登记本页的挂载代次，点名表清空等本页第一次补取重填。
    pub(crate) fn hold(&mut self) -> u64 {
        self.last_holder += 1;
        self.holder = self.last_holder;
        self.want([]);
        self.holder
    }

    /// 页卸载：只撤销自己这一代（新页可能已经挂上）。没有页挂着就不追平——旧修订的值留着当「脏」值，下次挂载的
    /// 补取按过期重取（同 `pages::matches` 不可见只标脏、切回再拉的口径，IR2-H-05）。
    pub(crate) fn release(&mut self, holder: u64) {
        if self.holder == holder {
            self.holder = 0;
            self.want([]);
        }
    }

    /// 该键要不要发请求（缺失或过期、没失败过、不在途）；要发就登记在途并交出这条在途（TS `ensureDeckStats` 的
    /// 取数半边）。
    pub(crate) fn claim(&mut self, key: &str, rev: i64) -> Option<Flight> {
        let fresh = self.entries.get(key).is_some_and(|(_, r)| *r == rev);
        if fresh || self.failed.contains(key) || self.inflight.contains_key(key) {
            return None;
        }
        self.last_gen += 1;
        let flight = Flight {
            gen: self.last_gen,
            rev,
        };
        self.idle.retain(|k| k != key);
        self.inflight.insert(key.to_owned(), flight);
        Some(flight)
    }

    /// 认领回包：代次对得上才撤在途位、交出这条在途；对不上（重复 / 迟到的旧回包）返回 `None`。
    fn take_flight(&mut self, key: &str, gen: u64) -> Option<Flight> {
        if self.inflight.get(key).is_some_and(|f| f.gen == gen) {
            self.inflight.remove(key)
        } else {
            None
        }
    }

    /// 回包所属修订已不是当前修订、当前挂着的页仍点名这一键：按当前修订再登记一条在途（A05）。修订号只比相等
    /// （同 [`StatsBook::sync_rev`]：宿主重建库后可能变小）。每个修订至多追一次：追平请求的修订就是当时的当前
    /// 修订，它回来时修订没再变就到此为止，失败则按当前修订记失败、不再自动重发。
    fn chase(&mut self, key: &str, flight: Flight) -> Option<Flight> {
        if flight.rev == self.store_rev || !self.wanted.contains(key) {
            return None;
        }
        self.claim(key, self.store_rev)
    }

    /// 成功回包：写入并清失败记忆（旧修订的值也写：追平期间照显旧值、不回骨架，IR2-H-02）。
    /// 代次对不上整包丢弃。
    pub(crate) fn settle_ok(&mut self, key: &str, gen: u64, stats: DeckStats) -> Settled {
        let Some(flight) = self.take_flight(key, gen) else {
            return Settled::default();
        };
        self.failed.remove(key);
        let changed = self.entries.get(key).is_none_or(|(prev, _)| *prev != stats);
        self.entries.insert(key.to_owned(), (stats, flight.rev));
        let next = self.chase(key, flight);
        self.retire(key);
        Settled { changed, next }
    }

    /// 失败回包（信封 `ok: false` 或 IPC 拒绝）：当前修订的失败记住，同一修订内不再自动重发；旧修订的失败不记到
    /// 当前修订头上（旧值照显），转去追平。代次对不上整包丢弃。
    pub(crate) fn settle_err(&mut self, key: &str, gen: u64) -> Settled {
        let Some(flight) = self.take_flight(key, gen) else {
            return Settled::default();
        };
        if flight.rev == self.store_rev {
            self.failed.insert(key.to_owned());
            self.retire(key);
            return Settled {
                changed: true,
                next: None,
            };
        }
        let next = self.chase(key, flight);
        self.retire(key);
        Settled {
            changed: false,
            next,
        }
    }

    /// 「重试」：清掉该键的失败记忆（下一次补取重新发 IPC，TS `retryDeckStats`）。
    pub(crate) fn retry(&mut self, key: &str) -> bool {
        if !self.entries.contains_key(key) {
            self.idle.retain(|k| k != key);
        }
        self.failed.remove(key)
    }

    /// 清空全部失败记忆（卡组库重载开始时，TS `onStart`）；返回是否清掉了东西。
    pub(crate) fn clear_failures(&mut self) -> bool {
        let had = !self.failed.is_empty();
        self.failed.clear();
        self.idle.retain(|key| self.entries.contains_key(key));
        had
    }

    /// 当前形态：失败优先（同 TS `deckRecordText` / `fillDeckRecord` 的判定顺序；卡组页
    /// `if (!stats || deckStatsFailed.has(key)) return` 同口径）。
    pub(crate) fn view(&self, key: &str) -> StatsView<'_> {
        if self.failed.contains(key) {
            return StatsView::Failed;
        }
        match self.entries.get(key) {
            Some((stats, _)) => StatsView::Ready(stats),
            None => StatsView::Loading,
        }
    }
}

/* ───────────────────────── 分析（D1-16 / R-07 / R-10） ───────────────────────── */

/// 卡库代次（D1-16）：发布 revision / 状态 / 语言 / 张数 / build 任一换代，旧分析自然落空。
/// `status` 是 `CardsDbStatus` 的线上字面量（`ready` / `downloading` …）。
pub(crate) fn db_gen(
    status: &str,
    locale: &str,
    count: i64,
    build: Option<i64>,
    revision: u64,
) -> String {
    let build = build.map(|b| b.to_string()).unwrap_or_default();
    format!("{status}:{locale}:{count}:{build}:{revision}")
}

/// 分析缓存键 = 卡库代次 + 卡组码。
pub(crate) fn analysis_key(card_gen: &str, code: &str) -> String {
    format!("{card_gen}|{code}")
}

/// 卡库代次 + 卡组码 → 分析（`None` = 宿主回 `null` / 卡组页记下的拒绝，面板写「分析失败」）；有界，按插入序淘汰。
#[derive(Debug, Default)]
pub(crate) struct AnalysisBook {
    entries: HashMap<String, Option<DeckAnalysis>>,
    order: Vec<String>,
    inflight: HashSet<String>,
}

/// 某个键的分析该怎么画。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum PanelState {
    /// 分析在途：先不画（TS 等 `analyzeDeck` 回来才重绘）
    Pending,
    /// 没有可用分析（宿主回 `null` / IPC 拒绝 / 卡库换代后未重取）：卡组库 `.note.err`「分析失败」
    Missing,
    Ready(Box<DeckAnalysis>),
}

impl AnalysisBook {
    /// 要不要发 `analyze-deck`（未缓存、不在途）；要发就登记在途。
    pub(crate) fn claim(&mut self, key: &str) -> bool {
        if self.entries.contains_key(key) || self.inflight.contains(key) {
            return false;
        }
        self.inflight.insert(key.to_owned());
        true
    }

    /// 记下分析（`null` 也记，TS `rememberDeckAnalysis(code, null)`）：重写已有键先删后插，超上限丢最旧（`setBounded`）。
    pub(crate) fn remember(&mut self, key: String, value: Option<DeckAnalysis>) {
        self.inflight.remove(&key);
        self.order.retain(|k| k != &key);
        self.order.push(key.clone());
        self.entries.insert(key, value);
        while self.order.len() > ANALYSIS_CACHE_MAX {
            let oldest = self.order.remove(0);
            self.entries.remove(&oldest);
        }
    }

    /// IPC 拒绝（卡组库口径）：不缓存（下次可重试，R-07），只撤在途位。
    pub(crate) fn forget_inflight(&mut self, key: &str) {
        self.inflight.remove(key);
    }

    pub(crate) fn panel(&self, key: &str) -> PanelState {
        match self.entries.get(key) {
            Some(Some(a)) => PanelState::Ready(Box::new(a.clone())),
            Some(None) => PanelState::Missing,
            None if self.inflight.contains(key) => PanelState::Pending,
            None => PanelState::Missing,
        }
    }
}

/* ───────────────────────── 共用底账与变更通知 ───────────────────────── */

/// 两页共用的底账。
#[derive(Debug, Default)]
pub(crate) struct DeckCache {
    pub(crate) stats: StatsBook,
    pub(crate) analysis: AnalysisBook,
}

/// 哪一本账（变更通知按本分开：统计回包不让分析面板重画，反之亦然）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Stats,
    Analysis,
}

/// 两本账的修订号信号。
struct Revs {
    stats: ArcRwSignal<u64>,
    analysis: ArcRwSignal<u64>,
}

impl Revs {
    fn of(&self, part: Part) -> &ArcRwSignal<u64> {
        match part {
            Part::Stats => &self.stats,
            Part::Analysis => &self.analysis,
        }
    }
}

thread_local! {
    static CACHE: RefCell<DeckCache> = RefCell::new(DeckCache::default());
    static REVS: Revs = Revs {
        stats: ArcRwSignal::new(0),
        analysis: ArcRwSignal::new(0),
    };
}

/// 读底账（借用期间不要 `await`、不要 [`touch`]）。
pub(crate) fn with_cache<R>(f: impl FnOnce(&DeckCache) -> R) -> R {
    CACHE.with_borrow(f)
}

/// 写底账（同上）；写完由调用方 [`touch`] 对应的那本账。
pub(crate) fn with_cache_mut<R>(f: impl FnOnce(&mut DeckCache) -> R) -> R {
    CACHE.with_borrow_mut(f)
}

/// 订阅某本账：在视图闭包 / `Memo` / `Effect` 里读账前调。
pub(crate) fn track(part: Part) {
    REVS.with(|r| r.of(part).track());
}

/// 某本账变了：刷新订阅了它的视图（当前挂着的那一页）。
pub(crate) fn touch(part: Part) {
    REVS.with(|r| r.of(part).update(|n| *n = n.wrapping_add(1)));
}

/* ───────────────────────── 取数（两页共用） ───────────────────────── */

#[derive(Debug, Serialize)]
struct CodeArgs {
    code: String,
}

#[derive(Debug, Serialize)]
struct DeckStatsArgs<'a> {
    payload: Vec<&'a DeckStatsBatchQuery>,
}

struct StatsJob {
    key: String,
    query: DeckStatsBatchQuery,
    flight: Flight,
}

/// 一批卡组的统计按需补取（TS `ensureDeckStats` 的取数半边；卡组库 `refreshDeckLibStats` 传整张列表，卡组页传当前
/// 卡组）：matchesRevision 变了只作废失败记忆、旧值照显；缺失或过期、没失败过、不在途的合为一次
/// `get-deck-stats-batch`（带卡组名，U8 / UI-21）。卡组码为空的跳过。本次点名的键记作追平对象（A05）：在途被拒的那几套，
/// 旧回包回来后由 [`fetch_stats_batch`] 按当前修订批量补取。
pub(crate) fn ensure_stats<'a>(rev: i64, decks: impl IntoIterator<Item = (&'a str, &'a str)>) {
    let (cleared, jobs) = with_cache_mut(|c| {
        let cleared = c.stats.sync_rev(rev);
        let decks: Vec<(String, &str, &str)> = decks
            .into_iter()
            .filter(|(code, _)| !code.is_empty())
            .map(|(code, name)| (stats_key(code, name), code, name))
            .collect();
        c.stats.want(decks.iter().map(|(key, _, _)| key.clone()));
        let jobs: Vec<StatsJob> = decks
            .into_iter()
            .filter_map(|(key, code, name)| {
                let flight = c.stats.claim(&key, rev)?;
                Some(StatsJob {
                    key,
                    query: DeckStatsBatchQuery {
                        deck_code: code.to_owned(),
                        deck_name: Some(name.to_owned()),
                    },
                    flight,
                })
            })
            .collect();
        (cleared, jobs)
    });
    if cleared {
        touch(Part::Stats);
    }
    if !jobs.is_empty() {
        spawn_local(fetch_stats_batch(jobs));
    }
}

/// 统计页挂载时调一次（组件体内）：登记「有页在看统计」，卸载时自动撤销本页这一代。没有页挂着时旧回包不追平，
/// 只留旧值当「脏」值，下次挂载的补取按过期重取（A05，见 [`StatsBook::release`]）。
pub(crate) fn hold_stats() {
    let holder = with_cache_mut(|c| c.stats.hold());
    on_cleanup(move || with_cache_mut(|c| c.stats.release(holder)));
}

/// 每批一次 IPC、一次视图通知；逐键仍由 generation 认领。旧修订中仍被页面点名的键合成下一批，直到追平或失败。
async fn fetch_stats_batch(mut jobs: Vec<StatsJob>) {
    while !jobs.is_empty() {
        let args = DeckStatsArgs {
            payload: jobs.iter().map(|job| &job.query).collect(),
        };
        let res = bridge::cmd_reply_with(
            "get_deck_stats_batch",
            &args,
            crate::tree_de::deck_stats_batch,
        )
        .await;
        if let Err(err) = &res {
            bridge::report_error("get-deck-stats-batch", err);
        }
        let stats = match res {
            Ok(IpcReply::Data(reply)) if reply.ok && reply.stats.len() == jobs.len() => {
                Some(reply.stats)
            }
            Ok(IpcReply::Data(reply)) if reply.ok => {
                bridge::report_error(
                    "get-deck-stats-batch",
                    &bridge::BridgeError::Decode(format!(
                        "expected {} stats, got {}",
                        jobs.len(),
                        reply.stats.len()
                    )),
                );
                None
            }
            _ => None,
        };
        let (changed, next) = with_cache_mut(|c| {
            let mut stats = stats.map(Vec::into_iter);
            let mut changed = false;
            let mut next = Vec::new();
            for mut job in jobs {
                let settled = match stats.as_mut().and_then(Iterator::next) {
                    Some(stats) => c.stats.settle_ok(&job.key, job.flight.gen, stats),
                    None => c.stats.settle_err(&job.key, job.flight.gen),
                };
                changed |= settled.changed;
                if let Some(flight) = settled.next {
                    job.flight = flight;
                    next.push(job);
                }
            }
            (changed, next)
        });
        if changed {
            touch(Part::Stats);
        }
        jobs = next;
    }
}

/// 发一次 `analyze-deck`（调用方已对这个键 [`AnalysisBook::claim`] 过）：回包（含 `null`）记进分析账并 [`touch`]。
/// 被拒（桥失败 / 失败信封）时 `remember_rejection` 定口径——卡组页记成 `null`（TS `renderDeckContentInner` 的
/// `rememberDeckAnalysis(code, null)`），卡组库只撤在途位、下次可重试（R-07）。返回是否被拒（调用方据此给反馈）。
pub(crate) async fn fetch_analysis(key: String, code: String, remember_rejection: bool) -> bool {
    let res = bridge::cmd_reply_with(
        "analyze_deck",
        &CodeArgs { code },
        crate::tree_de::deck_analysis,
    )
    .await;
    if let Err(err) = &res {
        bridge::report_error("analyze-deck", err);
    }
    let rejected = with_cache_mut(|c| match res {
        Ok(IpcReply::Data(value)) => {
            c.analysis.remember(key, value);
            false
        }
        _ => {
            if remember_rejection {
                c.analysis.remember(key, None);
            } else {
                c.analysis.forget_inflight(&key);
            }
            true
        }
    });
    touch(Part::Analysis);
    rejected
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 按线上 JSON 造一份统计：必有键都要写上，可选键用不到就不写。
    fn stats(w: i64, l: i64, rate: i64) -> DeckStats {
        serde_json::from_value(serde_json::json!({
            "scope": "active", "activeLimit": 2000, "listKey": "k",
            "w": w, "l": l, "tied": 0, "total": w + l, "rate": rate,
            "rateTone": "wr-mid", "byOpp": {}, "byNameCount": 0
        }))
        .expect("统计样例")
    }

    fn assert_retention(book: &StatsBook) {
        let idle: HashSet<_> = book.idle.iter().collect();
        assert_eq!(
            idle.len(),
            book.idle.len(),
            "no duplicate retirement metadata"
        );
        assert!(idle.len() <= STATS_IDLE_MAX);
        for key in &idle {
            assert!(!book.wanted.contains(*key) && !book.inflight.contains_key(*key));
            assert!(book.entries.contains_key(*key) || book.failed.contains(*key));
        }
        for key in book.entries.keys().chain(book.failed.iter()) {
            assert!(
                book.wanted.contains(key) || book.inflight.contains_key(key) || idle.contains(key),
                "every cached key must have an owner or an idle slot"
            );
        }
    }

    #[test]
    fn stats_large_visible_library_keeps_all_values_and_failures() {
        let mut book = StatsBook::default();
        let page = book.hold();
        book.sync_rev(1);
        let keys: Vec<_> = (0..512)
            .map(|n| stats_key("CODE", &n.to_string()))
            .collect();
        book.want(keys.clone());
        for (n, key) in keys.iter().enumerate() {
            let flight = book.claim(key, 1).unwrap();
            if n % 4 == 0 {
                book.settle_err(key, flight.gen);
            } else {
                book.settle_ok(key, flight.gen, stats(3, 1, 75));
            }
            assert_retention(&book);
        }
        assert_eq!(book.entries.len(), 384);
        assert_eq!(book.failed.len(), 128);
        book.want(keys.clone());
        for (n, key) in keys.iter().enumerate() {
            assert_eq!(
                book.claim(key, 1),
                None,
                "no repeated requests after settling"
            );
            if n % 4 == 0 {
                assert_eq!(book.view(key), StatsView::Failed);
            } else {
                assert!(matches!(book.view(key), StatsView::Ready(s) if s.w == 3));
            }
        }
        book.release(page);
        assert_eq!(book.entries.len() + book.failed.len(), STATS_IDLE_MAX);
        assert_retention(&book);
    }

    #[test]
    fn stats_recent_page_cache_is_reused_and_revisiting_protects_it() {
        let mut book = StatsBook::default();
        book.sync_rev(1);
        for n in 0..STATS_IDLE_MAX {
            let key = n.to_string();
            book.want([key.clone()]);
            let flight = book.claim(&key, 1).unwrap();
            book.settle_ok(&key, flight.gen, stats(3, 1, 75));
        }
        book.want([]);
        assert_eq!(book.idle.first().unwrap(), "0");
        let page = book.hold();
        book.want(["0".into()]);
        assert_eq!(
            book.claim("0", 1),
            None,
            "page switch reuses current revision"
        );
        book.release(page);
        assert_eq!(
            book.idle.last().unwrap(),
            "0",
            "revisited value retires last"
        );
        book.want(["new".into()]);
        let flight = book.claim("new", 1).unwrap();
        book.settle_ok("new", flight.gen, stats(4, 1, 80));
        book.want([]);
        assert!(matches!(book.view("0"), StatsView::Ready(_)));
        assert_eq!(
            book.view("1"),
            StatsView::Loading,
            "oldest idle value evicted"
        );
        assert_retention(&book);
    }

    #[test]
    fn stats_inflight_old_value_survives_idle_pressure_and_chases_on_return() {
        let mut book = StatsBook::default();
        let page = book.hold();
        book.sync_rev(1);
        book.want(["pending".into()]);
        let first = book.claim("pending", 1).unwrap();
        book.settle_ok("pending", first.gen, stats(3, 1, 75));
        book.sync_rev(2);
        let pending = book.claim("pending", 2).unwrap();
        book.release(page);
        for n in 0..512 {
            let key = n.to_string();
            let flight = book.claim(&key, 2).unwrap();
            book.settle_ok(&key, flight.gen, stats(1, 0, 100));
            assert_retention(&book);
        }
        assert!(matches!(book.view("pending"), StatsView::Ready(s) if s.w == 3));
        assert_eq!(book.inflight.get("pending"), Some(&pending));
        book.hold();
        book.want(["pending".into()]);
        book.sync_rev(3);
        assert_eq!(
            book.claim("pending", 3),
            None,
            "old flight still owns the key"
        );
        let next = book
            .settle_ok("pending", pending.gen, stats(4, 1, 80))
            .next
            .unwrap();
        assert_eq!(next.rev, 3);
        assert_eq!(book.settle_err("pending", pending.gen), Settled::default());
        assert_eq!(book.inflight.get("pending"), Some(&next));
        book.settle_ok("pending", next.gen, stats(5, 1, 83));
        assert!(matches!(book.view("pending"), StatsView::Ready(s) if s.w == 5));
        assert_retention(&book);
    }

    #[test]
    fn stats_late_batch_after_unmount_is_bounded_and_never_chased() {
        let mut book = StatsBook::default();
        let page = book.hold();
        book.sync_rev(1);
        let keys: Vec<_> = (0..512).map(|n| n.to_string()).collect();
        book.want(keys.clone());
        let flights: Vec<_> = keys.iter().map(|key| book.claim(key, 1).unwrap()).collect();
        book.release(page);
        book.sync_rev(2);
        for (key, flight) in keys.iter().zip(flights) {
            assert_eq!(book.settle_ok(key, flight.gen, stats(3, 1, 75)).next, None);
            assert_retention(&book);
        }
        assert!(book.inflight.is_empty());
        assert_eq!(book.entries.len(), STATS_IDLE_MAX);
        assert_eq!(book.view("0"), StatsView::Loading);
        assert!(matches!(book.view("511"), StatsView::Ready(_)));
        assert!(
            book.claim("511", 2).is_some(),
            "returning page refreshes stale value"
        );
        assert_retention(&book);
    }

    #[test]
    fn stats_retry_and_revision_remove_failure_only_retirement_metadata() {
        let mut book = StatsBook::default();
        book.sync_rev(1);
        for key in ["failed", "old-value"] {
            let flight = book.claim(key, 1).unwrap();
            if key == "old-value" {
                book.settle_ok(key, flight.gen, stats(3, 1, 75));
            } else {
                book.settle_err(key, flight.gen);
            }
        }
        assert!(book.retry("failed"));
        assert_eq!(book.idle, ["old-value"]);
        let flight = book.claim("failed", 1).unwrap();
        book.settle_err("failed", flight.gen);
        assert!(book.sync_rev(2));
        assert_eq!(book.idle, ["old-value"]);
        assert!(matches!(book.view("old-value"), StatsView::Ready(_)));
        assert_retention(&book);
    }

    #[test]
    fn stats_retention_is_bounded_after_repeated_renames_and_deletion() {
        let mut book = StatsBook::default();
        let page = book.hold();
        book.sync_rev(1);
        for n in 0..1024 {
            let key = stats_key("CODE", &format!("renamed-{n}"));
            book.want([key.clone()]);
            let flight = book.claim(&key, 1).unwrap();
            book.settle_ok(&key, flight.gen, stats(3, 1, 75));
            assert!(
                book.entries.len() <= 129,
                "only current plus 128 idle values"
            );
            assert_retention(&book);
        }
        book.release(page);
        assert!(
            book.entries.len() <= 128,
            "unmount retires the current value"
        );
    }

    #[test]
    fn stats_idle_failure_memory_is_bounded_without_retrying_visible_failures() {
        let mut book = StatsBook::default();
        let page = book.hold();
        book.sync_rev(1);
        for n in 0..1024 {
            let key = stats_key("CODE", &format!("failed-{n}"));
            book.want([key.clone()]);
            let flight = book.claim(&key, 1).unwrap();
            book.settle_err(&key, flight.gen);
            assert_eq!(book.view(&key), StatsView::Failed);
            assert_eq!(book.claim(&key, 1), None, "visible failure must not spin");
            assert!(book.failed.len() <= 129, "failed keys must also be bounded");
            assert_retention(&book);
        }
        book.release(page);
        assert!(book.failed.len() <= 128);
    }

    #[test]
    fn stats_key_carries_name_u8() {
        assert_eq!(stats_key("AAECAR8=", "快攻猎"), "AAECAR8=\u{0}快攻猎");
        assert_ne!(
            stats_key("A", "x"),
            stats_key("A", "y"),
            "名字不同即另一套统计"
        );
    }

    #[test]
    fn stats_failure_is_remembered_within_a_revision() {
        // rendererDeckLib：单套卡组的统计失败会被记住，同一修订内不再空转重发；重试清掉失败记忆
        let mut book = StatsBook::default();
        let key = stats_key("AAECAR8=", "快攻猎");
        assert!(!book.sync_rev(1));
        let flight = book.claim(&key, 1).expect("首次缺失：发");
        assert_eq!(book.claim(&key, 1), None, "在途：不重复发");
        assert!(book.settle_err(&key, flight.gen).changed);
        assert_eq!(book.view(&key), StatsView::Failed);
        assert_eq!(book.claim(&key, 1), None, "失败已记住：同一修订内不再发");
        assert!(book.retry(&key));
        assert_eq!(book.view(&key), StatsView::Loading);
        assert!(book.claim(&key, 1).is_some(), "重试后重新发");
    }

    #[test]
    fn stats_revision_change_keeps_old_values_and_rebuilds_only_on_change() {
        // IR2-H-02：版本号变了照显旧值、逐套重取；回包数字没变不触发重建，变了才重建一次
        let mut book = StatsBook::default();
        let keys = ["a", "b", "c"].map(|n| stats_key("CODE", n));
        book.sync_rev(1);
        for key in &keys {
            let flight = book.claim(key, 1).expect("首次缺失：发");
            assert!(
                book.settle_ok(key, flight.gen, stats(5, 1, 50)).changed,
                "首次有值：变了"
            );
        }
        for key in &keys {
            assert_eq!(book.claim(key, 1), None, "同一修订内不重复发");
        }
        assert!(!book.sync_rev(2), "没有失败记忆可清：版本号变化本身不重建");
        let mut flights = Vec::new();
        for key in &keys {
            assert!(
                matches!(book.view(key), StatsView::Ready(s) if s.w == 5),
                "重取期间照显旧值，不回骨架"
            );
            flights.push(book.claim(key, 2).expect("过期：逐套重取"));
        }
        let ok = |book: &mut StatsBook, i: usize, w: i64| {
            book.settle_ok(&keys[i], flights[i].gen, stats(w, 1, 50))
        };
        assert!(!ok(&mut book, 0, 5).changed, "数字没变");
        assert!(!ok(&mut book, 1, 5).changed);
        assert!(ok(&mut book, 2, 6).changed, "数字变了");
        for key in &keys {
            assert_eq!(book.claim(key, 2), None, "同一修订内不重复发");
        }
    }

    #[test]
    fn stats_revision_change_forgets_failures() {
        let mut book = StatsBook::default();
        let key = stats_key("C", "n");
        book.sync_rev(1);
        let first = book.claim(&key, 1).expect("首次缺失：发");
        book.settle_err(&key, first.gen);
        assert!(book.sync_rev(2), "清掉了失败记忆");
        let second = book.claim(&key, 2).expect("新修订重新发");
        assert!(book.settle_ok(&key, second.gen, stats(1, 0, 100)).changed);
        assert!(matches!(book.view(&key), StatsView::Ready(_)));
    }

    #[test]
    fn reload_start_clears_failures_without_dropping_values() {
        // 卡组库重载开始（TS `onStart`）：失败记忆清空、已有数字留着
        let mut book = StatsBook::default();
        let (bad, good) = (stats_key("AAE", "快攻猎"), stats_key("AAE", "控制猎"));
        book.sync_rev(1);
        let fb = book.claim(&bad, 1).expect("bad 发");
        let fg = book.claim(&good, 1).expect("good 发");
        book.settle_err(&bad, fb.gen);
        book.settle_ok(&good, fg.gen, stats(3, 1, 75));
        assert!(book.clear_failures());
        assert_eq!(book.view(&bad), StatsView::Loading, "重载开始清失败记忆");
        assert!(matches!(book.view(&good), StatsView::Ready(s) if s.w == 3));
        assert!(!book.clear_failures(), "没东西可清");
    }

    /* ── A05：统计在途时修订前进，旧回包落账后就地追平 ── */

    /// 照 [`ensure_stats`] 的账面半边走一次补取：核对修订、点名、逐键 claim；发出的请求记进 `sent`。
    fn ensure(book: &mut StatsBook, rev: i64, keys: &[&String], sent: &mut Vec<Flight>) {
        book.sync_rev(rev);
        book.want(keys.iter().map(|k| (*k).clone()));
        for key in keys {
            sent.extend(book.claim(key, rev));
        }
    }

    #[test]
    fn stale_success_catches_up_to_current_revision_a05() {
        // 复现：42 在途 → 推 43（claim 被拒）→ 42 回包；修前请求数停在 1、停在 42 的结果
        let mut book = StatsBook::default();
        let key = stats_key("AAE", "快攻猎");
        let mut sent = Vec::new();
        ensure(&mut book, 42, &[&key], &mut sent);
        let f42 = sent[0];
        ensure(&mut book, 43, &[&key], &mut sent);
        assert_eq!(sent.len(), 1, "42 在途：不并发第二条");
        let settled = book.settle_ok(&key, f42.gen, stats(5, 1, 83));
        assert!(settled.changed, "旧修订的值先上屏（不回骨架，IR2-H-02）");
        assert!(matches!(book.view(&key), StatsView::Ready(s) if s.w == 5));
        let f43 = settled.next.expect("42 落后于 43：就地再取");
        sent.push(f43);
        assert_eq!(f43.rev, 43);
        assert!(f43.gen > f42.gen, "代次单调");
        ensure(&mut book, 43, &[&key], &mut sent);
        assert_eq!(sent.len(), 2, "追平在途：页面再补取也不重复发");
        let settled = book.settle_ok(&key, f43.gen, stats(6, 1, 86));
        assert_eq!(settled.next, None, "已追平：到此为止");
        assert!(settled.changed);
        assert!(matches!(book.view(&key), StatsView::Ready(s) if s.w == 6));
        ensure(&mut book, 43, &[&key], &mut sent);
        assert_eq!(sent.len(), 2, "最终显示 43、请求数 2");
    }

    #[test]
    fn stale_failure_is_not_charged_to_current_revision_a05() {
        // 变形：42 的失败回包落在 sync_rev(43) 之后，不能把 43 记成「统计失败」
        let mut book = StatsBook::default();
        let key = stats_key("AAE", "快攻猎");
        let mut sent = Vec::new();
        ensure(&mut book, 41, &[&key], &mut sent);
        book.settle_ok(&key, sent[0].gen, stats(4, 1, 80));
        ensure(&mut book, 42, &[&key], &mut sent);
        let f42 = sent[1];
        ensure(&mut book, 43, &[&key], &mut sent);
        let settled = book.settle_err(&key, f42.gen);
        assert!(!settled.changed, "旧修订失败不改账面");
        assert!(
            matches!(book.view(&key), StatsView::Ready(s) if s.w == 4),
            "不标 43 失败，旧值照显"
        );
        let f43 = settled.next.expect("再取 43");
        assert_eq!(f43.rev, 43);
        assert_eq!(book.claim(&key, 43), None, "追平在途：不重复发");
        assert!(book.settle_ok(&key, f43.gen, stats(5, 1, 83)).changed);
        assert!(matches!(book.view(&key), StatsView::Ready(s) if s.w == 5));
    }

    #[test]
    fn consecutive_revisions_catch_up_only_to_latest_a05() {
        // 42 → 43 → 44 连续变化：只追平到 44，在途始终 ≤ 1
        let mut book = StatsBook::default();
        let key = stats_key("AAE", "快攻猎");
        let mut sent = Vec::new();
        ensure(&mut book, 42, &[&key], &mut sent);
        ensure(&mut book, 43, &[&key], &mut sent);
        ensure(&mut book, 44, &[&key], &mut sent);
        assert_eq!(sent.len(), 1);
        assert_eq!(book.inflight.len(), 1);
        let next = book.settle_ok(&key, sent[0].gen, stats(5, 1, 83)).next;
        let f44 = next.expect("直接追 44，不经 43");
        assert_eq!(f44.rev, 44);
        assert_eq!(book.inflight.len(), 1);
        // 追平在途时修订又变：照样只拒绝、回来再追一次
        ensure(&mut book, 45, &[&key], &mut sent);
        assert_eq!(sent.len(), 1, "在途：不并发");
        let f45 = book
            .settle_ok(&key, f44.gen, stats(6, 1, 86))
            .next
            .expect("44 回来时修订已到 45：再追一次");
        assert_eq!(f45.rev, 45);
        assert_eq!(book.settle_ok(&key, f45.gen, stats(7, 1, 88)).next, None);
        assert!(book.inflight.is_empty());
    }

    #[test]
    fn mismatched_generation_reply_is_dropped_a05() {
        let mut book = StatsBook::default();
        let key = stats_key("AAE", "快攻猎");
        book.sync_rev(1);
        let f1 = book.claim(&key, 1).expect("首次缺失：发");
        assert!(book.settle_ok(&key, f1.gen, stats(5, 1, 83)).changed);
        book.sync_rev(2);
        let f2 = book.claim(&key, 2).expect("过期：重取");
        // 1 代的重复 / 迟到回包：成功、失败都整包丢弃，不动 2 代的在途位
        assert_eq!(
            book.settle_ok(&key, f1.gen, stats(9, 9, 50)),
            Settled::default()
        );
        assert_eq!(book.settle_err(&key, f1.gen), Settled::default());
        assert!(matches!(book.view(&key), StatsView::Ready(s) if s.w == 5));
        assert_eq!(book.claim(&key, 2), None, "2 代仍在途");
        assert!(book.settle_ok(&key, f2.gen, stats(6, 1, 86)).changed);
        assert_eq!(
            book.settle_ok(&key, f2.gen, stats(0, 0, 0)),
            Settled::default(),
            "同一代次第二次回包也丢弃"
        );
        assert!(matches!(book.view(&key), StatsView::Ready(s) if s.w == 6));
    }

    #[test]
    fn same_revision_failure_is_not_retried_automatically_a05() {
        let mut book = StatsBook::default();
        let key = stats_key("AAE", "快攻猎");
        let mut sent = Vec::new();
        ensure(&mut book, 42, &[&key], &mut sent);
        ensure(&mut book, 43, &[&key], &mut sent);
        let f43 = book.settle_err(&key, sent[0].gen).next.expect("追 43");
        let settled = book.settle_err(&key, f43.gen);
        assert!(settled.changed);
        assert_eq!(settled.next, None, "当前修订失败：停");
        assert_eq!(book.view(&key), StatsView::Failed);
        ensure(&mut book, 43, &[&key], &mut sent);
        assert_eq!(sent.len(), 1, "同一修订内不再自动发");
        assert!(book.retry(&key), "用户点重试");
        ensure(&mut book, 43, &[&key], &mut sent);
        assert_eq!(sent.len(), 2);
        book.settle_err(&key, sent[1].gen);
        ensure(&mut book, 44, &[&key], &mut sent);
        assert_eq!(sent.len(), 3, "下一次修订照常重取");
    }

    #[test]
    fn dropped_or_unmounted_keys_are_not_chased_a05() {
        // 卡组删了（下一次补取不再点名）：旧回包照写，但不为它追平、不复活
        let mut book = StatsBook::default();
        let (gone, kept) = (stats_key("AAE", "删掉的"), stats_key("AAE", "留着的"));
        let mut sent = Vec::new();
        let page = book.hold();
        ensure(&mut book, 42, &[&gone, &kept], &mut sent);
        ensure(&mut book, 43, &[&kept], &mut sent);
        assert_eq!(sent.len(), 2);
        assert_eq!(
            book.settle_ok(&gone, sent[0].gen, stats(1, 0, 100)).next,
            None
        );
        let f43 = book
            .settle_ok(&kept, sent[1].gen, stats(2, 0, 100))
            .next
            .expect("留着的照常追平");
        // 页卸了：不追平，旧值留作「脏」值；重新挂上后的补取按过期重取
        book.release(page);
        book.sync_rev(44); // 页不在时修订照样前进，但没有点名
        assert_eq!(book.settle_ok(&kept, f43.gen, stats(3, 0, 100)).next, None);
        assert!(matches!(book.view(&kept), StatsView::Ready(s) if s.w == 3));
        let page = book.hold();
        ensure(&mut book, 44, &[&kept], &mut sent);
        assert_eq!(sent.last().map(|f| f.rev), Some(44), "挂上后按过期重取");
        // 旧页晚卸载只撤自己这一代
        let newer = book.hold();
        book.want([kept.clone()]);
        book.release(page);
        assert!(book.wanted.contains(&kept), "新页的点名不被旧页卸载清掉");
        book.release(newer);
        assert!(book.wanted.is_empty());
    }

    #[test]
    fn analysis_key_changes_with_card_db_generation_d1_16() {
        // D1-16：卡库未就绪时的分析不跨卡库代次命中
        let cold = analysis_key(&db_gen("downloading", "zhCN", 0, None, 0), "AAE");
        let ready = analysis_key(&db_gen("ready", "zhCN", 36022, None, 1), "AAE");
        assert_eq!(cold, "downloading:zhCN:0::0|AAE");
        assert_ne!(cold, ready);
        assert_eq!(db_gen("ready", "enUS", 1, Some(2), 3), "ready:enUS:1:2:3");

        let mut book = AnalysisBook::default();
        assert!(book.claim(&cold));
        assert_eq!(book.panel(&cold), PanelState::Pending);
        book.remember(cold.clone(), None);
        assert_eq!(
            book.panel(&cold),
            PanelState::Missing,
            "宿主回 null：分析失败"
        );
        assert!(!book.claim(&cold), "同一代次内照常命中，不重发");
        assert_eq!(
            book.panel(&ready),
            PanelState::Missing,
            "换代后旧结果不命中"
        );
        assert!(book.claim(&ready), "换代后重新分析");
        book.remember(ready.clone(), None);
        let refreshed = analysis_key(&db_gen("ready", "zhCN", 36022, None, 2), "AAE");
        assert_ne!(ready, refreshed, "同 build、张数的内容更新也换代");
        assert!(book.claim(&refreshed), "内容更新不能命中旧的失败分析");
    }

    #[test]
    fn analysis_rejection_is_not_cached_r07() {
        let mut book = AnalysisBook::default();
        assert!(book.claim("k"));
        book.forget_inflight("k");
        assert_eq!(book.panel("k"), PanelState::Missing);
        assert!(book.claim("k"), "IPC 拒绝不缓存：下次可重试");
    }

    #[test]
    fn analysis_cache_is_bounded_and_rewrite_refreshes() {
        let mut book = AnalysisBook::default();
        for i in 0..ANALYSIS_CACHE_MAX {
            book.remember(format!("k{i}"), Some(DeckAnalysis::default()));
        }
        book.remember("k0".to_owned(), Some(DeckAnalysis::default()));
        book.remember("new".to_owned(), None);
        assert!(
            book.entries.contains_key("k0"),
            "重写过的 k0 成为最新，不被淘汰"
        );
        assert!(!book.entries.contains_key("k1"), "最旧的 k1 被淘汰");
        assert_eq!(book.entries.len(), ANALYSIS_CACHE_MAX);
        assert!(matches!(book.panel("k0"), PanelState::Ready(_)));
    }

    /// 两页共用一份：一页登记的在途 / 记下的结果，另一页按同一个键读到（TS 两页读同一个模块级 Map）。
    #[test]
    fn one_ledger_serves_both_pages() {
        let key = analysis_key(&db_gen("ready", "zhCN", 1, Some(7), 1), "AAE");
        let skey = stats_key("AAE", "我的卡组");
        // 卡组页发起
        assert!(with_cache_mut(|c| c.analysis.claim(&key)));
        let flight = with_cache_mut(|c| {
            c.stats.sync_rev(3);
            c.stats.claim(&skey, 3)
        })
        .expect("卡组页发起统计");
        // 卡组库读到在途、不重复发
        assert!(!with_cache_mut(|c| c.analysis.claim(&key)), "在途不重复发");
        assert_eq!(with_cache(|c| c.analysis.panel(&key)), PanelState::Pending);
        assert_eq!(with_cache_mut(|c| c.stats.claim(&skey, 3)), None);
        // 回包写进同一份，两页都命中
        with_cache_mut(|c| {
            c.analysis
                .remember(key.clone(), Some(DeckAnalysis::default()));
            c.stats.settle_ok(&skey, flight.gen, stats(2, 1, 67));
        });
        assert!(matches!(
            with_cache(|c| c.analysis.panel(&key)),
            PanelState::Ready(_)
        ));
        assert!(with_cache(
            |c| matches!(c.stats.view(&skey), StatsView::Ready(s) if s.l == 1)
        ));
    }
}
