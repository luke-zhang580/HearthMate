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
//!   同一套在途去重、失败记忆与 `bridge::report_error`。
//!
//! 键：统计 `卡组码\0卡组名`（U8）；分析 `卡库代次|卡组码`（D1-16；代次 = 状态线上字面量:语言:张数:build，同 TS
//! `analysisKey`）。借用账本（[`with_cache`] / [`with_cache_mut`]）期间不要 `await`、不要 [`touch`]。

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use hm_contract::ipc::{DeckStats, DeckStatsReply, IpcReply};
use hm_contract::types::DeckAnalysis;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Serialize;

use crate::bridge;

/// 分析缓存上限（TS `DECK_ANALYSIS_CACHE_MAX`，R-10 有界、按插入序淘汰）。
pub(crate) const ANALYSIS_CACHE_MAX: usize = 128;

/* ───────────────────────── 战绩统计（IR2-H-02 / U8） ───────────────────────── */

/// 统计缓存的键：`卡组码\0卡组名`（统计口径是「同名 ∪ 同牌表」，名字不同即另一套统计，U8）。
pub(crate) fn stats_key(code: &str, name: &str) -> String {
    format!("{code}\u{0}{name}")
}

/// 每套卡组的战绩统计（TS `deckStatsByCode` / `deckStatsRevOf` / `deckStatsFailed` / `deckStatsInflight` /
/// `deckStatsStoreRev`）。
#[derive(Debug)]
pub(crate) struct StatsBook {
    /// 键 → (统计, 取到时的 matchesRevision)
    entries: HashMap<String, (DeckStats, i64)>,
    /// 失败的键：同一修订内不再自动重发（「统计失败」+ 重试）
    failed: HashSet<String>,
    inflight: HashSet<String>,
    /// 上次核对时的 matchesRevision（`-1` = 还没核对过）
    store_rev: i64,
}

impl Default for StatsBook {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            failed: HashSet::new(),
            inflight: HashSet::new(),
            store_rev: -1,
        }
    }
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

    /// 该键要不要发请求（缺失或过期、没失败过、不在途）；要发就登记在途（TS `ensureDeckStats` 的取数半边）。
    pub(crate) fn claim(&mut self, key: &str, rev: i64) -> bool {
        let fresh = self.entries.get(key).is_some_and(|(_, r)| *r == rev);
        if fresh || self.failed.contains(key) || self.inflight.contains(key) {
            return false;
        }
        self.inflight.insert(key.to_owned());
        true
    }

    /// 成功回包：写入并清失败记忆；返回数字是否真变了（没变不触发重建，IR2-H-02）。
    pub(crate) fn settle_ok(&mut self, key: &str, stats: DeckStats, rev: i64) -> bool {
        self.inflight.remove(key);
        self.failed.remove(key);
        let changed = self.entries.get(key).is_none_or(|(prev, _)| *prev != stats);
        self.entries.insert(key.to_owned(), (stats, rev));
        changed
    }

    /// 失败回包（信封 `ok: false` 或 IPC 拒绝）：记住失败，同一修订内不再自动重发。
    pub(crate) fn settle_err(&mut self, key: &str) {
        self.inflight.remove(key);
        self.failed.insert(key.to_owned());
    }

    /// 「重试」：清掉该键的失败记忆（下一次补取重新发 IPC，TS `retryDeckStats`）。
    pub(crate) fn retry(&mut self, key: &str) -> bool {
        self.failed.remove(key)
    }

    /// 清空全部失败记忆（卡组库重载开始时，TS `onStart`）；返回是否清掉了东西。
    pub(crate) fn clear_failures(&mut self) -> bool {
        let had = !self.failed.is_empty();
        self.failed.clear();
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

/// 卡库代次（D1-16）：状态 / 语言 / 张数 / build 任一换代，旧分析自然落空（TS `analysisKey` 的前缀）。
/// `status` 是 `CardsDbStatus` 的线上字面量（`ready` / `downloading` …）。
pub(crate) fn db_gen(status: &str, locale: &str, count: i64, build: Option<i64>) -> String {
    let build = build.map(|b| b.to_string()).unwrap_or_default();
    format!("{status}:{locale}:{count}:{build}")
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
#[serde(rename_all = "camelCase")]
struct DeckStatsQuery {
    deck_code: String,
    deck_name: String,
}

#[derive(Debug, Serialize)]
struct DeckStatsArgs {
    payload: DeckStatsQuery,
}

/// 一批卡组的统计按需补取（TS `ensureDeckStats` 的取数半边；卡组库 `refreshDeckLibStats` 传整张列表，卡组页传当前
/// 卡组）：matchesRevision 变了只作废失败记忆、旧值照显；缺失或过期、没失败过、不在途的逐套发一次
/// `get-deck-stats`（带卡组名，U8）。卡组码为空的跳过。
pub(crate) fn ensure_stats<'a>(rev: i64, decks: impl IntoIterator<Item = (&'a str, &'a str)>) {
    let (cleared, jobs) = with_cache_mut(|c| {
        let cleared = c.stats.sync_rev(rev);
        let jobs: Vec<(String, String, String)> = decks
            .into_iter()
            .filter(|(code, _)| !code.is_empty())
            .filter_map(|(code, name)| {
                let key = stats_key(code, name);
                c.stats
                    .claim(&key, rev)
                    .then(|| (key, code.to_owned(), name.to_owned()))
            })
            .collect();
        (cleared, jobs)
    });
    if cleared {
        touch(Part::Stats);
    }
    for (key, code, name) in jobs {
        spawn_local(fetch_stats(key, code, name, rev));
    }
}

/// `get-deck-stats` 一套；回包数字没变不触发重建（IR2-H-02）。失败信封与桥失败同按失败记住。
async fn fetch_stats(key: String, code: String, name: String, rev: i64) {
    let args = DeckStatsArgs {
        payload: DeckStatsQuery {
            deck_code: code,
            deck_name: name,
        },
    };
    let res: Result<IpcReply<DeckStatsReply>, _> = bridge::cmd_reply("get_deck_stats", &args).await;
    if let Err(err) = &res {
        bridge::report_error("get-deck-stats", err);
    }
    let changed = with_cache_mut(|c| match res {
        Ok(IpcReply::Data(reply)) if reply.ok => c.stats.settle_ok(&key, reply.stats, rev),
        _ => {
            c.stats.settle_err(&key);
            true
        }
    });
    if changed {
        touch(Part::Stats);
    }
}

/// 发一次 `analyze-deck`（调用方已对这个键 [`AnalysisBook::claim`] 过）：回包（含 `null`）记进分析账并 [`touch`]。
/// 被拒（桥失败 / 失败信封）时 `remember_rejection` 定口径——卡组页记成 `null`（TS `renderDeckContentInner` 的
/// `rememberDeckAnalysis(code, null)`），卡组库只撤在途位、下次可重试（R-07）。返回是否被拒（调用方据此给反馈）。
pub(crate) async fn fetch_analysis(key: String, code: String, remember_rejection: bool) -> bool {
    let res: Result<IpcReply<Option<DeckAnalysis>>, _> =
        bridge::cmd_reply("analyze_deck", &CodeArgs { code }).await;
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

    /// 按线上 JSON 造一份统计（契约加可选字段时不必跟着改）。
    fn stats(w: i64, l: i64, rate: i64) -> DeckStats {
        serde_json::from_value(serde_json::json!({
            "scope": "active", "activeLimit": 2000, "listKey": "k",
            "w": w, "l": l, "tied": 0, "total": w + l, "rate": rate,
            "byOpp": {}, "byNameCount": 0
        }))
        .expect("统计样例")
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
        assert!(book.claim(&key, 1), "首次缺失：发");
        assert!(!book.claim(&key, 1), "在途：不重复发");
        book.settle_err(&key);
        assert_eq!(book.view(&key), StatsView::Failed);
        assert!(!book.claim(&key, 1), "失败已记住：同一修订内不再发");
        assert!(book.retry(&key));
        assert_eq!(book.view(&key), StatsView::Loading);
        assert!(book.claim(&key, 1), "重试后重新发");
    }

    #[test]
    fn stats_revision_change_keeps_old_values_and_rebuilds_only_on_change() {
        // IR2-H-02：版本号变了照显旧值、逐套重取；回包数字没变不触发重建，变了才重建一次
        let mut book = StatsBook::default();
        let keys = ["a", "b", "c"].map(|n| stats_key("CODE", n));
        book.sync_rev(1);
        for key in &keys {
            assert!(book.claim(key, 1));
            assert!(book.settle_ok(key, stats(5, 1, 50), 1), "首次有值：变了");
        }
        for key in &keys {
            assert!(!book.claim(key, 1), "同一修订内不重复发");
        }
        assert!(!book.sync_rev(2), "没有失败记忆可清：版本号变化本身不重建");
        for key in &keys {
            assert!(
                matches!(book.view(key), StatsView::Ready(s) if s.w == 5),
                "重取期间照显旧值，不回骨架"
            );
            assert!(book.claim(key, 2), "过期：逐套重取");
        }
        assert!(!book.settle_ok(&keys[0], stats(5, 1, 50), 2), "数字没变");
        assert!(!book.settle_ok(&keys[1], stats(5, 1, 50), 2));
        assert!(book.settle_ok(&keys[2], stats(6, 1, 50), 2), "数字变了");
        for key in &keys {
            assert!(!book.claim(key, 2), "同一修订内不重复发");
        }
    }

    #[test]
    fn stats_revision_change_forgets_failures() {
        let mut book = StatsBook::default();
        let key = stats_key("C", "n");
        book.sync_rev(1);
        assert!(book.claim(&key, 1));
        book.settle_err(&key);
        assert!(book.sync_rev(2), "清掉了失败记忆");
        assert!(book.claim(&key, 2), "新修订重新发");
        assert!(book.settle_ok(&key, stats(1, 0, 100), 2));
        assert!(matches!(book.view(&key), StatsView::Ready(_)));
    }

    #[test]
    fn reload_start_clears_failures_without_dropping_values() {
        // 卡组库重载开始（TS `onStart`）：失败记忆清空、已有数字留着
        let mut book = StatsBook::default();
        let (bad, good) = (stats_key("AAE", "快攻猎"), stats_key("AAE", "控制猎"));
        book.sync_rev(1);
        assert!(book.claim(&bad, 1) && book.claim(&good, 1));
        book.settle_err(&bad);
        book.settle_ok(&good, stats(3, 1, 75), 1);
        assert!(book.clear_failures());
        assert_eq!(book.view(&bad), StatsView::Loading, "重载开始清失败记忆");
        assert!(matches!(book.view(&good), StatsView::Ready(s) if s.w == 3));
        assert!(!book.clear_failures(), "没东西可清");
    }

    #[test]
    fn analysis_key_changes_with_card_db_generation_d1_16() {
        // D1-16：卡库未就绪时的分析不跨卡库代次命中
        let cold = analysis_key(&db_gen("downloading", "zhCN", 0, None), "AAE");
        let ready = analysis_key(&db_gen("ready", "zhCN", 36022, None), "AAE");
        assert_eq!(cold, "downloading:zhCN:0:|AAE");
        assert_ne!(cold, ready);
        assert_eq!(db_gen("ready", "enUS", 1, Some(2)), "ready:enUS:1:2");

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
        let key = analysis_key(&db_gen("ready", "zhCN", 1, Some(7)), "AAE");
        let skey = stats_key("AAE", "我的卡组");
        // 卡组页发起
        assert!(with_cache_mut(|c| c.analysis.claim(&key)));
        assert!(with_cache_mut(|c| {
            c.stats.sync_rev(3);
            c.stats.claim(&skey, 3)
        }));
        // 卡组库读到在途、不重复发
        assert!(!with_cache_mut(|c| c.analysis.claim(&key)), "在途不重复发");
        assert_eq!(with_cache(|c| c.analysis.panel(&key)), PanelState::Pending);
        assert!(!with_cache_mut(|c| c.stats.claim(&skey, 3)));
        // 回包写进同一份，两页都命中
        with_cache_mut(|c| {
            c.analysis
                .remember(key.clone(), Some(DeckAnalysis::default()));
            c.stats.settle_ok(&skey, stats(2, 1, 67), 3);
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
