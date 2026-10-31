//! `.stats-grid` 四张分桶卡（M-06；对照 `src/renderer/src/appMatches/charts.ts` 的 `renderMatchCharts`
//! 四宫格段、`renderBarSummary` / `appendBarRow` / `durationOrdered` / `fillStatsPending`）。
//!
//! 数据只读 `MatchesCtx.summary.barRows`（r10 补缺：宿主从 `byClass` / `vsClass` / `byCoin` / `byDuration` 派生的
//! `WlBarRowVM`，行序、胜率、色阶、低样本都已算好；IR-H2-04：只算非战棋局）。摘要缺席时四卡给骨架（失败退避中
//! 写「统计暂不可用」，IR2-A-01）；摘要 `total = 0`（只有战棋局 / 筛到战棋）时整块 `display:none`，与趋势卡一致；
//! 摘要缺席且已加载记录里没有非战棋局时也收起（[`super::trend::charts_collapsed`]，w-d2b D-2）。
//! 前端只剩取词（职业 / 先后手 / 时长标签）与「色阶类名 → 形状类名」的映射。

use crate::app::MainMatchSummary as MatchSummary;
use hm_contract::match_views::MatchBarRowsVM;
use hm_contract::types::WlBarRowVM;
use leptos::prelude::*;

use super::trend::charts_collapsed;
use super::MatchesCtx;
use crate::app::use_app;
use crate::i18n::Tr;
use crate::pages::{t_enum, tip_kv_attrs, tone_shape, wire_str};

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

    /// 宿主给这张卡的行（已按展示顺序排好）。
    fn rows(self, r: &MatchBarRowsVM) -> &[WlBarRowVM] {
        match self {
            Self::ByClass => &r.by_class,
            Self::VsClass => &r.vs_class,
            Self::ByCoin => &r.by_coin,
            Self::ByDuration => &r.by_duration,
        }
    }

    /// 桶键 → 行标签（`renderMatchCharts` 的 `labelClass` / `labelCoin` / `labelDuration`）。
    fn label(self, tr: Tr, key: &str) -> String {
        match self {
            Self::ByClass | Self::VsClass => class_label(tr, key),
            Self::ByCoin => coin_label(tr, key),
            Self::ByDuration => duration_label(tr, key),
        }
    }
}

/// 单行条形统计的数据（`appendBarRow` 的入参 + 已拼好的文案）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct BarRow {
    /// 大写职业键（挂 `.klass-tile.sm`）；未知职业 / 非职业桶为 `None`
    klass: Option<String>,
    label: String,
    /// 胜率百分比整数（宿主 `rate`；无决出局为 0）
    rate: i64,
    /// 色阶类名（宿主 `rateTone` 的线上字面量：`wr-high` / `wr-mid` / `wr-low`）
    tone: String,
    /// `matches.barLine`：`w-l (rate%)`
    text: String,
    /// 悬停键值表（胜 / 负 / 胜率 [/ 样本少]）
    kv: Vec<(String, String)>,
}

/// 一行（`appendBarRow`）：读宿主算好的 `WlBarRowVM`（胜率 / 色阶 / 低样本）；`klass` 传原始桶键（`_` / 空串
/// 不挂 tile，同 TS `klass && klass !== '_'`）。
pub(crate) fn bar_row(tr: Tr, label: String, klass: Option<&str>, b: &WlBarRowVM) -> BarRow {
    let rate = b.rate;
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
    if b.low_sample {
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
        tone: wire_str(&b.rate_tone).unwrap_or_default(),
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

/// 一张卡的全部行（`renderBarSummary` 的四处调用点）：行序照宿主（职业 / 先后手按局数降序，时长固定短 / 中 / 长，
/// IR2-E-25）。旧宿主没给 `barRows` 时为空（写「暂无统计数据」）。
fn card_rows(tr: Tr, s: &MatchSummary, card: BarCard) -> Vec<BarRow> {
    let Some(rows) = s.bar_rows.as_ref() else {
        return Vec::new();
    };
    let class_card = matches!(card, BarCard::ByClass | BarCard::VsClass);
    card.rows(rows)
        .iter()
        .map(|b| {
            let klass = class_card.then_some(b.key.as_str());
            bar_row(tr, card.label(tr, &b.key), klass, b)
        })
        .collect()
}

/// 一行条形统计（label + track + 数值；形状是主通道、颜色是副通道 §3.8）。
fn bar_row_view(row: BarRow) -> impl IntoView {
    let (kv_json, kv_title) = tip_kv_attrs(&row.kv).unzip();
    let tone = row.tone;
    let fill_class = format!("bar-fill {tone}");
    let text_class = format!("bar-text shape {} {tone}", tone_shape(&tone));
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
    rows.into_iter()
        .map(bar_row_view)
        .map(IntoAny::into_any)
        .collect_view()
        .into_any()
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
    // IR-H2-04：只有战棋局（摘要 total = 0）时整块收起；摘要缺席时已加载记录里有非战棋局才留位置给骨架，
    // 否则（含首页拉取失败且无记录）同样收起（与趋势卡同一判定，见模块头）
    let display = move || {
        let total = mc.summary.with(|s| s.as_ref().map(|s| s.total));
        charts_collapsed(total, mc.has_constructed.get()).then_some("none")
    };
    let cards = BarCard::ALL
        .into_iter()
        .map(|card| stats_card(tr, mc, card))
        .map(IntoAny::into_any)
        .collect_view();
    view! { <div class="stats-grid col-12" style:display=display>{cards}</div> }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::WrTone;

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

    /// 宿主算好的一行（胜率 / 色阶 / 低样本照宿主口径写死；口径用例在 hm-data `matches::panels`）。
    fn row(
        key: &str,
        w: i64,
        l: i64,
        total: i64,
        rate: i64,
        tone: WrTone,
        low: bool,
    ) -> WlBarRowVM {
        WlBarRowVM {
            key: key.to_owned(),
            w,
            l,
            tied: total - w - l,
            total,
            rate,
            rate_tone: tone,
            low_sample: low,
        }
    }

    #[test]
    fn bar_row_reads_host_rate_tone_and_low_sample() {
        let tr = tr_with(&[
            ("matches.barLine", "{w}-{l} ({rate}%)"),
            ("state.sampleN", "样本 {n}"),
        ]);
        let b = bar_row(
            tr,
            "法师".to_owned(),
            Some("mage"),
            &row("mage", 1, 7, 300, 13, WrTone::Low, false),
        );
        assert_eq!(b.rate, 13);
        assert_eq!(b.tone, "wr-low", "色阶读宿主 rateTone 的线上字面量");
        assert_eq!(b.text, "1-7 (13%)");
        assert_eq!(b.klass.as_deref(), Some("MAGE"), "data-klass 大写");
        assert_eq!(b.kv.len(), 3, "宿主说样本够时不挂低样本行");
        let thin = bar_row(
            tr,
            "未知".to_owned(),
            Some("_"),
            &row("_", 0, 0, 2, 0, WrTone::Low, true),
        );
        assert_eq!(thin.klass, None, "未知职业不挂 tile");
        assert_eq!(
            thin.kv.last(),
            Some(&("state.lowSample".to_owned(), "样本 2".to_owned()))
        );
        assert_eq!(
            bar_row(
                tr,
                String::new(),
                Some(""),
                &row("", 1, 0, 1, 100, WrTone::High, true)
            )
            .klass,
            None,
            "空键同样不挂 tile"
        );
    }

    #[test]
    fn cards_follow_host_order_and_label_keys() {
        let tr = tr_with(&[
            ("class.MAGE", "法师"),
            ("misc.unknown", "未知"),
            ("matches.filter.durShort", "< 5 分钟"),
            ("matches.filter.durMid", "5–15 分钟"),
            ("matches.filter.durLong", "> 15 分钟"),
            ("matches.filter.play", "先手"),
            ("matches.filter.coin", "后手"),
        ]);
        let s = MatchSummary {
            bar_rows: Some(MatchBarRowsVM {
                by_class: vec![
                    row("PRIEST", 1, 7, 300, 13, WrTone::Low, false),
                    row("MAGE", 5, 3, 250, 63, WrTone::High, false),
                    row("_", 1, 1, 2, 50, WrTone::Mid, true),
                ],
                vs_class: Vec::new(),
                by_coin: vec![
                    row("play", 2, 2, 4, 50, WrTone::Mid, true),
                    row("coin", 1, 0, 1, 100, WrTone::High, true),
                ],
                by_duration: vec![
                    row("short", 0, 2, 2, 0, WrTone::Low, true),
                    row("mid", 3, 3, 6, 50, WrTone::Mid, true),
                    row("long", 1, 0, 1, 100, WrTone::High, true),
                    row("weird", 9, 0, 9, 100, WrTone::High, true),
                ],
            }),
            ..MatchSummary::default()
        };
        let labels = |card| {
            card_rows(tr, &s, card)
                .into_iter()
                .map(|r| r.label)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            labels(BarCard::ByClass),
            ["PRIEST", "法师", "未知"],
            "行序照宿主；缺译回原文"
        );
        assert!(card_rows(tr, &s, BarCard::VsClass).is_empty());
        assert_eq!(labels(BarCard::ByCoin), ["先手", "后手"]);
        assert_eq!(
            labels(BarCard::ByDuration),
            ["< 5 分钟", "5–15 分钟", "> 15 分钟", "weird"],
            "IR2-E-25：短 / 中 / 长由宿主排好"
        );
        assert_eq!(
            card_rows(tr, &s, BarCard::ByCoin)[0].klass,
            None,
            "非职业桶不挂 tile"
        );
        assert!(
            card_rows(tr, &MatchSummary::default(), BarCard::ByClass).is_empty(),
            "旧宿主没给 barRows：空组"
        );
    }
}
