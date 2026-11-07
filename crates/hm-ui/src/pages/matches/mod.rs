//! M-06 战绩页：筛选、分页明细、统计与回放。
//!
//! 两个包分工（`impl/r9/WASM-BRIEF-w2B.md` §2 / §3）：
//!
//! - w2-ui-matches-a（本文件与下列子模块）：页框与列表——页头 IO（[`head`]）、范围说明 / 加载失败横幅、
//!   筛选卡（[`filters`]）、指标行与只有战棋时的战棋四格（[`metrics`]）、归档概览（[`archive`]）、明细表 +
//!   分页 + 展开详情 + 逐步回放 + 逐回合复盘 + 空态（[`table`] / [`detail`] / [`replay`] / [`board_replay`]），
//!   以及数据拉取（[`fetch`]：分页 / 摘要的序号丢弃旧响应、失败退避）与页内状态（[`store`]）；
//! - w2-ui-matches-b：统计卡片（趋势、四张分桶卡、原型对阵矩阵、留牌统计、战棋统计卡）；会话复盘卡
//!   [`MatchesSessionCard`] 也在这里实现，但只在首页画。
//!   各卡渲染**自己的根元素**；数据经 [`MatchesCtx`] 共享。
//!
//! 页面分三个视图（页头 `#matches-views`），筛选共用、一次只显示一个：「对局」= 指标行 + 明细表（默认）；
//! 「统计」= 趋势、分桶、原型对阵、留牌、归档；「战棋」= 战棋统计卡。三组照常挂载，切走的一组只是
//! `display:none`（外层 `display:contents`，卡片仍是页面网格的直接格子）：比按视图重建省主窗体积，切回也不重拉。
//!
//! 数据只读宿主：分页行（`get-match-page`，宿主已按筛选过滤，前端不再二次筛）、摘要（`get-match-summary`，
//! 含 w2-host-matches 追加的 `filterOptions` / `bgOnlyMetrics` 等投影）、单局留牌对比（行上的
//! `mulliganView`）、归档概览（`get-archive-summary`）、逐回合复盘（`get-match-replay`）。拉取失败一律
//! 经 `bridge::report_error` 落日志。
//!
//! 页内状态放 `thread_local`（[`store`]），与 TS 的模块级 `st` 同寿命：壳切走本页会销毁组件，切回时照旧
//! （筛选、已加载的页、展开行、回放游标都在）。

mod archive;
mod board_replay;
mod chart_table;
mod detail;
mod fetch;
mod filters;
mod head;
mod metrics;
mod replay;
mod store;
mod table;

// w2-ui-matches-b 的统计卡片（文件由 b 包提供，编排者合并后接上）
mod archetype_matrix;
mod bar_stats;
mod bg_stats;
mod mulligan_stats;
mod session;
mod sparkline;
mod trend;

use leptos::prelude::*;

use self::archetype_matrix::ArchetypeMatrixCard;
use self::bar_stats::MatchesStatsGrid;
use self::bg_stats::BgStatsCard;
use self::mulligan_stats::MulliganStatsCard;
use self::store::{sto, MatchView};
use self::trend::MatchesTrendCard;
use super::lang_or_default;
use crate::app::{use_app, AppCtx, Tab};
use crate::i18n::Tr;

pub(crate) use self::fetch::latest_rows;
// 今日会话回顾不受筛选影响，放在首页
pub(crate) use self::session::MatchesSessionCard;
pub(crate) use self::table::match_cells;

/// 状态页的更新入口即使在战棋筛选下也须可达；本次挂载临时露出原型库管理卡（它在统计视图里）。
pub(crate) fn open_archetypes(ctx: AppCtx) {
    archetype_matrix::reveal_library();
    sto(|s| s.view.set(MatchView::Stats));
    crate::app::deep_link(ctx, Tab::Matches, Some("btn-archetypes-refresh".to_owned()));
}

/// 首页点开一局：切到对局视图并展开这一局（这一局不在当前筛选结果里时只切页）。
pub(crate) fn open_match(ctx: AppCtx, key: String) {
    sto(|s| {
        s.view.set(MatchView::Games);
        s.expanded.update(|e| {
            e.insert(key);
        });
    });
    crate::app::activate(ctx, Tab::Matches);
}

/// 导出期间 disabled 会使按钮失焦；等响应式属性更新后，只归还落到 body 的焦点。
/// 页面 / 明细卸载时信号可能已销毁，迟到回包不再写信号或抢走当前页焦点。
fn finish_export(busy: RwSignal<bool>, trigger: Option<web_sys::Element>) {
    if busy.try_set(false).is_some() {
        return;
    }
    let Some(trigger) = trigger else {
        return;
    };
    request_animation_frame(move || {
        if trigger.is_connected()
            && trigger
                .owner_document()
                .and_then(|d| d.active_element())
                .is_some_and(|active| active.tag_name() == "BODY")
        {
            crate::feedback::focus_quietly(&trigger);
        }
    });
}

/* ───────────────────────── 包间接口（WASM-BRIEF-w2B §3） ───────────────────────── */

/// 战绩页上下文：本页在 [`MatchesPage`] 里 `provide_context`，统计卡片（w2-ui-matches-b）用
/// `expect_context::<MatchesCtx>()` 读。各信号与本页的持久状态（[`store`]）是同一份底账，切页不丢。
#[derive(Clone, Copy)]
pub(crate) struct MatchesCtx {
    /// 最近一次成功的 get-match-summary 回包（含 rank_series 等宿主投影）；None = 尚未到且无缓存
    pub(crate) summary: RwSignal<Option<std::sync::Arc<crate::app::MainMatchSummary>>>,
    /// 摘要请求失败（有旧缓存时页面仍显示旧数据并标失败态）
    pub(crate) summary_failed: RwSignal<bool>,
    /// 当前筛选（get-match-summary / get-archetype-matrix 共用）
    pub(crate) query: RwSignal<MatchQuery>,
    /// 「含归档」勾选
    pub(crate) include_archived: RwSignal<bool>,
    /// 战绩数据版本（帧里战绩变化时递增；b 的自拉取数据——原型矩阵——据此失效重拉）
    pub(crate) rev: RwSignal<u64>,
    /// 已加载记录（`get-match-page` 各页）里有没有非战棋局（TS `renderChartsPending` 的 `hasConstructed`）：
    /// 摘要缺席时趋势卡 / 四宫格据此决定留骨架还是收起（w-d2b D-2，见 [`trend::charts_collapsed`]）
    pub(crate) has_constructed: Memo<bool>,
}

/// 战绩筛选（线上 camelCase）：`get-match-page` / `get-match-summary` /
/// `get-archetype-matrix` / `export-matches-csv` 共用。「含归档」是统计范围，单独放在
/// [`MatchesCtx::include_archived`]。
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MatchQuery {
    #[serde(skip_serializing_if = "hm_contract::match_sort::MatchSort::is_default")]
    pub(crate) sort: hm_contract::match_sort::MatchSort,
    pub(crate) game_type: String,
    pub(crate) my_class: String,
    pub(crate) result: String,
    pub(crate) opp_name: String,
    pub(crate) format_type: String,
    pub(crate) month: String,
    pub(crate) opp_class: String,
    pub(crate) note: String,
    pub(crate) coin_play: String,
    pub(crate) duration: String,
    pub(crate) rank_tier: String,
}

/* ───────────────────────── 页内共用句柄 ───────────────────────── */

/// 子模块共用的句柄（`Copy`，可放进视图闭包）。
#[derive(Clone, Copy)]
pub(super) struct Env {
    pub(super) ctx: AppCtx,
    pub(super) tr: Tr,
    pub(super) m: MatchesCtx,
    /// 界面语言（无帧时 `zh-CN`）：时间格式化用；切语言时依赖它的块整块重建（同 TS 指纹含 lang）
    pub(super) lang: Memo<String>,
}

/* ───────────────────────── 页面 ───────────────────────── */

/// 战绩页（`#tab-matches`）。壳按 `Tab::Matches` 路由到这里。
#[component]
pub(crate) fn MatchesPage() -> impl IntoView {
    let ctx = use_app();
    let tr = ctx.tr;
    let m = store::matches_ctx();
    provide_context(m);
    let lang = Memo::new(move |_| {
        ctx.state
            .with(|s| lang_or_default(s.as_ref().map_or("", |s| s.lang.as_str())))
    });
    let env = Env { ctx, tr, m, lang };

    fetch::install(ctx);
    replay::install();
    board_replay::install(ctx);
    let shown = move |v: MatchView| sto(|s| s.view.get()) == v;

    view! {
        <section
            id="tab-matches"
            class="tab"
            class:active=move || ctx.tab.with(|t| matches!(t, Tab::Matches))
        >
            {head::page_head(env)}
            {head::scope_note(env)}
            {head::load_error_banner(env)}
            {filters::filter_card(env)}
            <div class="matches-view" class:hidden=move || !shown(MatchView::Games)>
                {metrics::metrics_row(env)}
                {metrics::bg_metrics_row(env)}
                {table::table_card(env)}
            </div>
            <div class="matches-view" class:hidden=move || !shown(MatchView::Stats)>
                {head::view_empty(env, MatchView::Stats)}
                <MatchesTrendCard/>
                <MatchesStatsGrid/>
                <ArchetypeMatrixCard/>
                <MulliganStatsCard/>
                {archive::archive_card(env)}
            </div>
            <div class="matches-view" class:hidden=move || !shown(MatchView::Bg)>
                {head::view_empty(env, MatchView::Bg)}
                <BgStatsCard/>
            </div>
        </section>
    }
    .into_any()
}
