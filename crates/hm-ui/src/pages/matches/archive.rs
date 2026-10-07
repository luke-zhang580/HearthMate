//! 归档概览 `#matches-archive`（对照 `appMatches/archiveOverview.ts`，r6-archive，IR2-D-05 / C2-11）。
//!
//! 只描述归档本身（宿主 `get-archive-summary` 读归档按月聚合索引），**不随筛选与「含归档」变**：拉取由
//! [`super::fetch`] 按战绩版本号去重。没有归档时整卡隐藏；只有战棋归档时不出胜率 / 月份两格，按月区换成
//! 一句说明。胜率与按月胜负只算非战棋（IR-H2-04③）。
//!
//! 与 TS 的差异：按月条与总胜率的「胜率百分数 + 色阶」宿主回包里没有（只有胜负桶），这里照
//! `renderBarSummary` 的公式算（已登记缺字段：建议回包追加 `monthRows: WlBarRowVM[]` 与 `rate`，
//! 与 w2-ui-matches-b 的分桶卡共用同一份行渲染）。

use hm_contract::ipc::ArchiveSummaryReply;
use leptos::prelude::*;

use super::store::{sto, SAMPLE_MIN};
use super::Env;
use crate::i18n::Tr;
use crate::pages::{js_round, tip_kv_attrs, wr_shape, wr_tone};

/// 概览一格（`appendMiniMetric`：悬停说明挂在值上）。
#[derive(Clone, Debug, PartialEq)]
struct Mini {
    label: String,
    value: String,
    tip: Option<String>,
}

/// 按月一行（`appendBarRow` 的输入）。
#[derive(Clone, Debug, PartialEq)]
struct BarRow {
    label: String,
    w: i64,
    l: i64,
    rate: i64,
    total: i64,
}

#[derive(Clone, Debug, PartialEq)]
struct ArchiveModel {
    minis: Vec<Mini>,
    /// 按月（新 → 旧）；只有战棋归档时 `None`
    months: Option<Vec<BarRow>>,
    /// 只有战棋归档时的说明
    bg_only: String,
}

/// 胜率百分数（平局不进分母，无胜负为 0）。
fn rate_of(w: i64, l: i64) -> i64 {
    if w + l > 0 {
        js_round(w as f64 / (w + l) as f64 * 100.0) as i64
    } else {
        0
    }
}

/// 月份范围：同一个月只写一次。
fn month_range(tr: Tr, first: Option<&str>, last: Option<&str>) -> String {
    match (first, last) {
        (Some(first), Some(last)) if first == last => first.to_owned(),
        (Some(first), Some(last)) => tr.fmt(
            "matches.archive.monthRange",
            &[("from", first), ("to", last)],
        ),
        _ => "—".to_owned(),
    }
}

fn archive_model(tr: Tr, data: &ArchiveSummaryReply) -> Option<ArchiveModel> {
    if data.total <= 0 {
        return None;
    }
    let has_non_bg = data.non_bg_total > 0;
    let mut minis = vec![
        Mini {
            label: tr.get("matches.archive.games"),
            value: data.total.to_string(),
            tip: None,
        },
        Mini {
            label: tr.get("matches.archive.bgGames"),
            value: data.bg_total.to_string(),
            tip: None,
        },
    ];
    if has_non_bg {
        let (w, l, tied) = data
            .months
            .values()
            .fold((0, 0, 0), |(w, l, t), b| (w + b.w, l + b.l, t + b.tied));
        let value = if w + l > 0 {
            format!("{}%", rate_of(w, l))
        } else {
            "—".to_owned()
        };
        let (w_s, l_s, tied_s) = (w.to_string(), l.to_string(), tied.to_string());
        let tip = tr.fmt_plural(
            "matches.archive.winrateTip",
            data.non_bg_total,
            &[
                ("w", w_s.as_str()),
                ("l", l_s.as_str()),
                ("tied", tied_s.as_str()),
            ],
        );
        minis.push(Mini {
            label: tr.get("matches.archive.winrate"),
            value,
            tip: Some(tip),
        });
        minis.push(Mini {
            label: tr.get("matches.archive.months"),
            value: month_range(
                tr,
                data.first_month.as_deref(),
                data.last_month.as_deref(),
            ),
            tip: None,
        });
    }
    // 按月：新 → 旧（与战绩表同序）
    let months = has_non_bg.then(|| {
        let mut keys: Vec<&String> = data.months.keys().collect();
        keys.sort_unstable();
        keys.reverse();
        keys.into_iter()
            .filter_map(|key| {
                data.months.get(key).map(|b| BarRow {
                    label: key.clone(),
                    w: b.w,
                    l: b.l,
                    rate: rate_of(b.w, b.l),
                    total: b.total,
                })
            })
            .collect()
    });
    let bg_only = if has_non_bg {
        String::new()
    } else {
        tr.fmt_plural("matches.archive.bgOnly", data.bg_total, &[])
    };
    Some(ArchiveModel {
        minis,
        months,
        bg_only,
    })
}

fn mini_view(m: Mini) -> impl IntoView {
    let class = if m.value == "—" { "value empty" } else { "value" };
    let tip = m.tip;
    view! {
        <div class="metric mini">
            <div class="label">{m.label}</div>
            <div class=class data-tip=tip.clone() title=tip>
                {m.value}
            </div>
        </div>
    }
}

/// 单行条形（`appendBarRow`：label / track / 数字 + 形状；样本量进键值 tooltip，§5.5）。
fn bar_row(tr: Tr, row: BarRow) -> impl IntoView {
    let tone = wr_tone(row.rate as f64);
    let shape = wr_shape(row.rate as f64);
    let (w, l, rate) = (row.w.to_string(), row.l.to_string(), row.rate.to_string());
    let mut kv = vec![
        (tr.get("matches.filter.won"), w.clone()),
        (tr.get("matches.filter.lost"), l.clone()),
        (tr.get("matches.metric.winrate"), format!("{rate}%")),
    ];
    if row.total > 0 && row.total < SAMPLE_MIN {
        let n = row.total.to_string();
        kv.push((
            tr.get("state.lowSample"),
            tr.fmt("state.sampleN", &[("n", n.as_str())]),
        ));
    }
    let (kv_json, kv_title) = tip_kv_attrs(&kv).unwrap_or_default();
    let text = tr.fmt(
        "matches.barLine",
        &[("w", w.as_str()), ("l", l.as_str()), ("rate", rate.as_str())],
    );
    let title = row.label.clone();
    let fill_class = format!("bar-fill {tone}");
    let width = format!("{rate}%");
    let text_class = format!("bar-text shape {shape} {tone}");
    view! {
        <div class="bar-row" data-tip-kv=kv_json data-tip-title=title title=kv_title>
            <div class="bar-label">
                <span>{row.label}</span>
            </div>
            <div class="bar-track">
                <div class=fill_class style:width=width></div>
            </div>
            <div class=text_class>{text}</div>
        </div>
    }
}

/// `#matches-archive` 整卡。
pub(super) fn archive_card(env: Env) -> impl IntoView {
    let tr = env.tr;
    let model = Memo::new(move |_| {
        sto(|s| {
            s.archive
                .with(|a| a.as_deref().and_then(|d| archive_model(tr, d)))
        })
    });
    let overview = move || {
        model.with(|m| {
            m.as_ref()
                .map(|m| m.minis.clone())
                .unwrap_or_default()
                .into_iter()
                .map(mini_view)
                .collect_view()
        })
    };
    let months = move || {
        let rows = model.with(|m| m.as_ref().and_then(|m| m.months.clone()));
        match rows {
            Some(rows) if rows.is_empty() => {
                view! { <p class="hint">{tr.t("matches.noStats")}</p> }.into_any()
            }
            Some(rows) => rows
                .into_iter()
                .map(|r| bar_row(tr, r))
                .collect_view()
                .into_any(),
            None => ().into_any(),
        }
    };
    view! {
        <div
            id="matches-archive"
            class="card stats-card matches-archive col-12"
            class:hidden=move || model.with(Option::is_none)
        >
            <h2 data-i18n="matches.archive.title">{tr.t("matches.archive.title")}</h2>
            <p class="hint" data-i18n="matches.archive.hint">{tr.t("matches.archive.hint")}</p>
            <div id="matches-archive-overview" class="bg-overview metric-row">{overview}</div>
            <div
                id="matches-archive-months-block"
                class="archive-months-block"
                class:hidden=move || model.with(|m| m.as_ref().is_some_and(|m| m.months.is_none()))
            >
                <h3 data-i18n="matches.archive.byMonth">{tr.t("matches.archive.byMonth")}</h3>
                <div id="matches-archive-months" class="bar-stats">{months}</div>
            </div>
            <p
                id="matches-archive-bgonly"
                class="hint"
                class:hidden=move || model.with(|m| m.as_ref().is_none_or(|m| m.months.is_some()))
            >
                {move || model.with(|m| m.as_ref().map(|m| m.bg_only.clone()).unwrap_or_default())}
            </p>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use hm_contract::types::MatchSummaryBucket;

    use super::*;
    use crate::i18n::I18n;

    fn tr() -> Tr {
        let tr = Tr::default();
        let mut dict = HashMap::new();
        dict.insert(
            "matches.archive.monthRange".to_owned(),
            "{from} – {to}".to_owned(),
        );
        dict.insert("matches.archive.bgOnly".to_owned(), "{n} 局战棋".to_owned());
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    fn bucket(w: i64, l: i64, tied: i64) -> MatchSummaryBucket {
        MatchSummaryBucket {
            w,
            l,
            tied,
            total: w + l + tied,
        }
    }

    #[test]
    fn archive_model_matches_ts_overview() {
        let tr = tr();
        let mut data = ArchiveSummaryReply {
            total: 12,
            non_bg_total: 10,
            bg_total: 2,
            first_month: Some("2026-06".into()),
            last_month: Some("2026-07".into()),
            ..ArchiveSummaryReply::default()
        };
        data.months.insert("2026-06".into(), bucket(3, 1, 0));
        data.months.insert("2026-07".into(), bucket(3, 2, 1));
        let m = archive_model(tr, &data).expect("有归档");
        let values: Vec<&str> = m.minis.iter().map(|x| x.value.as_str()).collect();
        assert_eq!(values, vec!["12", "2", "67%", "2026-06 – 2026-07"]);
        let months = m.months.expect("有非战棋归档");
        assert_eq!(months[0].label, "2026-07", "新 → 旧");
        assert_eq!(months[0].rate, 60);
        assert_eq!(months[1].rate, 75);
        assert!(m.bg_only.is_empty());
    }

    #[test]
    fn bg_only_archive_and_empty_archive() {
        let tr = tr();
        let bg = ArchiveSummaryReply {
            total: 4,
            bg_total: 4,
            ..ArchiveSummaryReply::default()
        };
        let m = archive_model(tr, &bg).expect("有归档");
        assert_eq!(m.minis.len(), 2, "只有战棋时不出胜率 / 月份两格");
        assert_eq!(m.months, None);
        assert_eq!(m.bg_only, "4 局战棋");
        assert_eq!(archive_model(tr, &ArchiveSummaryReply::default()), None);
        assert_eq!(month_range(tr, Some("2026-06"), Some("2026-06")), "2026-06");
        assert_eq!(month_range(tr, None, Some("2026-06")), "—");
    }
}
