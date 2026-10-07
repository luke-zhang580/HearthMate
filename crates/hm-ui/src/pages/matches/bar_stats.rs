//! `.stats-grid` 四张分桶卡（M-06；对照 `src/renderer/src/appMatches/charts.ts` 的 `renderMatchCharts`
//! 四宫格段、`renderBarSummary` / `appendBarRow` / `durationOrdered` / `fillStatsPending`）。
//!
//! 数据只读 `MatchesCtx.summary` 的 `byClass` / `vsClass` / `byCoin` / `byDuration`（IR-H2-04：只算非战棋局，
//! 宿主口径）。摘要缺席时四卡给骨架（失败退避中写「统计暂不可用」，IR2-A-01）；摘要 `total = 0`（只有
//! 战棋局 / 筛到战棋）时整块 `display:none`，与趋势卡一致。
//!
//! 行内胜率 `round(w / (w + l) × 100)` 与色阶阈值照 TS 前端算（同 w1 卡组页「本套对阵」的 `bar_rows`）：
//! 宿主目前只给分享图那 5 + 8 行的 `WlBarRowVM`，四宫格的桶没有现成投影（缺字段清单已登记）。

use hm_contract::types::{MatchSummary, MatchSummaryBucket};
use leptos::prelude::*;

use super::MatchesCtx;
use crate::app::use_app;
use crate::i18n::Tr;
use crate::pages::{js_round, t_enum, tip_kv_attrs, wr_shape, wr_tone};

/// 样本量阈值（`appMatches/ui.ts` 的 `SAMPLE_MIN`，§3.6）：低于它的行在悬停说明里补「样本少」。
const SAMPLE_MIN: i64 = 200;

/// 时长桶的固定顺序（短 / 中 / 长，口径同 `shared/matches.matchDurationBucket`）。
const DURATION_ORDER: [&str; 3] = ["short", "mid", "long"];

/// 四张卡（index.html 同序）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarCard {
    ByClass,
    VsClass,
    ByCoin,
    ByDuration,
}

impl BarCard {
    const ALL: [BarCard; 4] = [
        BarCard::ByClass,
        BarCard::VsClass,
        BarCard::ByCoin,
        BarCard::ByDuration,
    ];

    fn title_key(self) -> &'static str {
        match self {
            Self::ByClass => "matches.byClass",
            Self::VsClass => "matches.vsClass",
            Self::ByCoin => "matches.byCoin",
            Self::ByDuration => "matches.byDuration",
        }
    }

    fn box_id(self) -> &'static str {
        match self {
            Self::ByClass => "stats-by-class",
            Self::VsClass => "stats-vs-class",
            Self::ByCoin => "stats-by-coin",
            Self::ByDuration => "stats-by-duration",
        }
    }
}

/// 单行条形统计的数据（`appendBarRow` 的入参 + 已拼好的文案）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BarRow {
    /// 大写职业键（挂 `.klass-tile.sm`）；未知职业 / 非职业桶为 `None`
    klass: Option<String>,
    label: String,
    /// 胜率百分比整数（无决出局为 0）
    rate: i64,
    /// `matches.barLine`：`w-l (rate%)`
    text: String,
    /// 悬停键值表（胜 / 负 / 胜率 [/ 样本少]）
    kv: Vec<(String, String)>,
}

/// 一行（`appendBarRow`）：`klass` 传原始桶键（`_` / 空串不挂 tile，同 TS `klass && klass !== '_'`）。
pub(crate) fn bar_row(
    tr: Tr,
    label: String,
    klass: Option<&str>,
    b: &MatchSummaryBucket,
) -> BarRow {
    let decided = b.w + b.l;
    let rate = if decided > 0 {
        js_round(b.w as f64 / decided as f64 * 100.0) as i64
    } else {
        0
    };
    let (w, l, r) = (b.w.to_string(), b.l.to_string(), rate.to_string());
    let text = tr.fmt(
        "matches.barLine",
        &[("w", w.as_str()), ("l", l.as_str()), ("rate", r.as_str())],
    );
    let mut kv = vec![
        (tr.t("matches.filter.won")(), w),
        (tr.t("matches.filter.lost")(), l),
        (tr.t("matches.metric.winrate")(), format!("{rate}%")),
    ];
    if b.total > 0 && b.total < SAMPLE_MIN {
        let n = b.total.to_string();
        kv.push((
            tr.t("state.lowSample")(),
            tr.fmt("state.sampleN", &[("n", n.as_str())]),
        ));
    }
    BarRow {
        klass: klass
            .filter(|k| !k.is_empty() && *k != "_")
            .map(str::to_ascii_uppercase),
        label,
        rate,
        text,
        kv,
    }
}

/// 职业桶的标签：`_` 写「未知」，其余 `tEnum('class', key)`。
fn class_label(tr: Tr, key: &str) -> String {
    if key == "_" {
        tr.t("misc.unknown")()
    } else {
        t_enum(tr, "class", Some(key))
    }
}

fn coin_label(tr: Tr, key: &str) -> String {
    match key {
        "play" => tr.t("matches.filter.play")(),
        "coin" => tr.t("matches.filter.coin")(),
        other => other.to_owned(),
    }
}

fn duration_label(tr: Tr, key: &str) -> String {
    match key {
        "short" => tr.t("matches.filter.durShort")(),
        "mid" => tr.t("matches.filter.durMid")(),
        "long" => tr.t("matches.filter.durLong")(),
        other => other.to_owned(),
    }
}

/// 按局数降序（稳定排序：同局数保持宿主键序，同 TS `entries.sort((a, b) => b.total - a.total)`）。
fn by_games<'a>(
    groups: impl Iterator<Item = (&'a String, &'a MatchSummaryBucket)>,
) -> Vec<(&'a String, &'a MatchSummaryBucket)> {
    let mut entries: Vec<_> = groups.collect();
    entries.sort_by_key(|(_, b)| std::cmp::Reverse(b.total));
    entries
}

/// 一张卡的全部行（`renderBarSummary` 的四处调用点）。
fn card_rows(tr: Tr, s: &MatchSummary, card: BarCard) -> Vec<BarRow> {
    match card {
        BarCard::ByClass | BarCard::VsClass => {
            let groups = if card == BarCard::ByClass {
                &s.by_class
            } else {
                &s.vs_class
            };
            by_games(groups.iter())
                .into_iter()
                .map(|(k, b)| bar_row(tr, class_label(tr, k), Some(k.as_str()), b))
                .collect()
        }
        BarCard::ByCoin => by_games(s.by_coin.iter())
            .into_iter()
            .map(|(k, b)| bar_row(tr, coin_label(tr, k), None, b))
            .collect(),
        // 时长是有序类别：固定短 / 中 / 长，其余未知键按宿主键序跟在后面（IR2-E-25，keepOrder）
        BarCard::ByDuration => {
            let known = DURATION_ORDER
                .iter()
                .filter_map(|key| s.by_duration.get_key_value(*key));
            let rest = s
                .by_duration
                .iter()
                .filter(|(k, _)| !DURATION_ORDER.contains(&k.as_str()));
            known
                .chain(rest)
                .map(|(k, b)| bar_row(tr, duration_label(tr, k), None, b))
                .collect()
        }
    }
}

/// 一行条形统计（label + track + 数值；形状是主通道、颜色是副通道 §3.8）。
fn bar_row_view(row: BarRow) -> impl IntoView {
    let (kv_json, kv_title) = tip_kv_attrs(&row.kv).unzip();
    let rate = row.rate as f64;
    let tone = wr_tone(rate);
    let fill_class = format!("bar-fill {tone}");
    let text_class = format!("bar-text shape {} {tone}", wr_shape(rate));
    let width = format!("{}%", row.rate);
    let tip_title = (!row.label.is_empty()).then(|| row.label.clone());
    let tile = row.klass.map(|k| {
        view! { <span class="klass-tile sm" data-klass=k aria-hidden="true"></span> }
    });
    view! {
        <div class="bar-row" data-tip-kv=kv_json data-tip-title=tip_title title=kv_title>
            <div class="bar-label">
                {tile}
                <span>{row.label}</span>
            </div>
            <div class="bar-track">
                <div class=fill_class style:width=width></div>
            </div>
            <div class=text_class>{row.text}</div>
        </div>
    }
}

/// 一组行；空组写「暂无统计数据」（`appendNoStats`）。卡组库 / 归档概览的同款横条榜也可复用。
pub(crate) fn bar_rows_view(tr: Tr, rows: Vec<BarRow>) -> AnyView {
    if rows.is_empty() {
        return view! { <p class="hint">{tr.t("matches.noStats")}</p> }.into_any();
    }
    rows.into_iter().map(bar_row_view).collect_view().into_any()
}

/// 摘要缺席时的占位（`fillStatsPending(box, failed)`）：加载中三行骨架，失败一行说明。
fn pending_view(tr: Tr, failed: bool) -> AnyView {
    if failed {
        view! { <p class="hint">{tr.t("matches.summaryUnavailable")}</p> }.into_any()
    } else {
        view! {
            <div class="skel-row" aria-hidden="true"></div>
            <div class="skel-row" aria-hidden="true"></div>
            <div class="skel-row" aria-hidden="true"></div>
        }
        .into_any()
    }
}

fn stats_card(tr: Tr, mc: MatchesCtx, card: BarCard) -> impl IntoView {
    // 加载中（摘要未到且未失败）容器挂 aria-busy；摘要到了 / 失败时撤掉（IR2-A-01）
    let busy =
        move || (mc.summary.with(Option::is_none) && !mc.summary_failed.get()).then_some("true");
    let body = move || {
        let failed = mc.summary_failed.get();
        mc.summary.with(|s| match s {
            None => pending_view(tr, failed),
            Some(s) => bar_rows_view(tr, card_rows(tr, s, card)),
        })
    };
    view! {
        <div class="card stats-card">
            <h2 data-i18n=card.title_key()>{tr.t(card.title_key())}</h2>
            <div id=card.box_id() class="bar-stats" aria-busy=busy>
                {body}
            </div>
        </div>
    }
}

/// `.stats-grid` 四宫格（index.html `#tab-matches` 里 `.stats-grid` 1:1）。
#[component]
pub(crate) fn MatchesStatsGrid() -> impl IntoView {
    let tr = use_app().tr;
    let mc = expect_context::<MatchesCtx>();
    // IR-H2-04：只有战棋局（摘要 total = 0）时整块收起；摘要缺席时留位置给骨架（见模块头）
    let display = move || {
        mc.summary
            .with(|s| s.as_ref().is_some_and(|s| s.total == 0))
            .then_some("none")
    };
    let cards = BarCard::ALL
        .into_iter()
        .map(|card| stats_card(tr, mc, card))
        .collect_view();
    view! { <div class="stats-grid col-12" style:display=display>{cards}</div> }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::i18n::I18n;

    fn tr_with(pairs: &[(&str, &str)]) -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn bucket(w: i64, l: i64, total: i64) -> MatchSummaryBucket {
        MatchSummaryBucket {
            w,
            l,
            tied: total - w - l,
            total,
        }
    }

    fn summary(patch: serde_json::Value) -> MatchSummary {
        let mut base = serde_json::json!({
            "w": 0, "l": 0, "tied": 0, "total": 0,
            "byClass": {}, "vsClass": {}, "months": {}, "byCoin": {}, "byDuration": {},
            "facets": { "gameTypes": [], "myClasses": [], "formatTypes": [], "months": [], "oppClasses": [] },
            "bg": { "games": 0, "placeN": 0, "placeSum": 0, "top4": 0, "top1": 0, "heroes": {} }
        });
        if let (Some(obj), Some(extra)) = (base.as_object_mut(), patch.as_object()) {
            for (k, v) in extra {
                obj.insert(k.clone(), v.clone());
            }
        }
        serde_json::from_value(base).expect("摘要样例")
    }

    #[test]
    fn bar_row_rounds_like_js_and_flags_low_sample() {
        let tr = tr_with(&[
            ("matches.barLine", "{w}-{l} ({rate}%)"),
            ("state.sampleN", "样本 {n}"),
        ]);
        let row = bar_row(tr, "法师".to_owned(), Some("mage"), &bucket(1, 7, 300));
        assert_eq!(row.rate, 13, "1/8 = 12.5 → Math.round 进位");
        assert_eq!(row.text, "1-7 (13%)");
        assert_eq!(row.klass.as_deref(), Some("MAGE"), "data-klass 大写");
        assert_eq!(row.kv.len(), 3, "样本够时不挂低样本行");
        let thin = bar_row(tr, "未知".to_owned(), Some("_"), &bucket(0, 0, 2));
        assert_eq!(thin.rate, 0, "无决出局为 0");
        assert_eq!(thin.klass, None, "未知职业不挂 tile");
        assert_eq!(
            thin.kv.last(),
            Some(&("state.lowSample".to_owned(), "样本 2".to_owned()))
        );
        assert_eq!(
            bar_row(tr, String::new(), Some(""), &bucket(1, 0, 1)).klass,
            None,
            "空键同样不挂 tile"
        );
    }

    #[test]
    fn class_cards_sort_by_games_and_keep_host_order_on_ties() {
        let tr = tr_with(&[("class.MAGE", "法师"), ("misc.unknown", "未知")]);
        let s = summary(serde_json::json!({
            "byClass": {
                "_": { "w": 1, "l": 1, "tied": 0, "total": 2 },
                "MAGE": { "w": 5, "l": 3, "tied": 0, "total": 250 },
                "ROGUE": { "w": 0, "l": 0, "tied": 2, "total": 2 },
                "PRIEST": { "w": 1, "l": 7, "tied": 0, "total": 300 }
            }
        }));
        let rows = card_rows(tr, &s, BarCard::ByClass);
        assert_eq!(
            rows.iter().map(|r| r.label.as_str()).collect::<Vec<_>>(),
            ["PRIEST", "法师", "未知", "ROGUE"],
            "按局数降序；同数保持宿主顺序；缺译回原文"
        );
        assert!(card_rows(tr, &s, BarCard::VsClass).is_empty());
    }

    #[test]
    fn duration_card_is_short_mid_long_then_unknown_keys() {
        let tr = tr_with(&[
            ("matches.filter.durShort", "< 5 分钟"),
            ("matches.filter.durMid", "5–15 分钟"),
            ("matches.filter.durLong", "> 15 分钟"),
            ("matches.filter.play", "先手"),
            ("matches.filter.coin", "后手"),
        ]);
        let s = summary(serde_json::json!({
            "byDuration": {
                "weird": { "w": 9, "l": 0, "tied": 0, "total": 9 },
                "long": { "w": 1, "l": 0, "tied": 0, "total": 1 },
                "short": { "w": 0, "l": 2, "tied": 0, "total": 2 },
                "mid": { "w": 3, "l": 3, "tied": 0, "total": 6 }
            },
            "byCoin": {
                "coin": { "w": 1, "l": 0, "tied": 0, "total": 1 },
                "play": { "w": 2, "l": 2, "tied": 0, "total": 4 }
            }
        }));
        let labels = |card| {
            card_rows(tr, &s, card)
                .into_iter()
                .map(|r| r.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(BarCard::ByDuration),
            ["< 5 分钟", "5–15 分钟", "> 15 分钟", "weird"],
            "IR2-E-25：固定短 / 中 / 长，不按样本数"
        );
        assert_eq!(
            labels(BarCard::ByCoin),
            ["先手", "后手"],
            "先后手按局数降序"
        );
    }
}
