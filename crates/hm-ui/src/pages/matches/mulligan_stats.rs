//! 留牌统计卡 `#matches-mulligan`（F1-02，M-06；对照 `src/renderer/src/appMatches/mulligan.ts` 的**摘要级**部分：
//! `renderMulliganStats` / `renderSelected` / `renderGroupLine` / `renderGroupTable` / `lowSampleMark`）。
//!
//! 读 `MatchesCtx.summary.mulligan`（宿主全量口径，与其余汇总同一遍筛选）：按「卡组 × 对阵职业」选一组，逐张列
//! 起手次数、留牌率、留下 / 换掉时胜率、与云端建议一致（没有数值的格子留空）；`reliable = false` 的行写「样本不足」。摘要没有
//! `mulligan`（范围里没有带调度记录的对局）或摘要缺席时整卡隐藏。百分比读宿主的 `winRate` / `adviceRate` /
//! `keepRate` / `keptWr` / `replacedWr`（r10 补缺，TS `pctOrNull`），前端只拼 `n%` 与 `a/b` 比值说明。
//!
//! 组的选择是本页的临时状态（不进筛选键、不重新拉取），与 TS 的模块级变量同寿命（`thread_local`）；组不在新数据里
//! 时回到第一组。单局「留牌对比」（展开行，读 `MatchPageRow.mulliganView`）归 a 包的明细行。

use std::cell::RefCell;

use hm_contract::types::{MulliganCardStat, MulliganGroupStat, MulliganSummary};
use leptos::prelude::*;

use super::MatchesCtx;
use crate::app::use_app;
use crate::i18n::Tr;
use crate::pages::t_enum;

thread_local! {
    /// 当前选中的组（`deckKey|oppClass`，全部对手记 `*`），切走再切回本页照旧。
    static SELECTED: RefCell<String> = const { RefCell::new(String::new()) };
}

/// 组键：`deckKey|oppClass`（全部对手记 `*`）。
fn group_key(g: &MulliganGroupStat) -> String {
    format!("{}|{}", g.deck_key, g.opp_class.as_deref().unwrap_or("*"))
}

fn deck_label(tr: Tr, g: &MulliganGroupStat) -> String {
    if let Some(name) = g.deck_name.as_deref().filter(|n| !n.is_empty()) {
        return name.to_owned();
    }
    if g.deck_key == "_" {
        return tr.t("matches.mulligan.noDeck")();
    }
    match g.my_class.as_deref().filter(|c| !c.is_empty()) {
        Some(klass) => t_enum(tr, "class", Some(klass)),
        None => tr.t("misc.unknown")(),
    }
}

fn opp_label(tr: Tr, g: &MulliganGroupStat) -> String {
    match g.opp_class.as_deref() {
        None => tr.t("matches.mulligan.allOpp")(),
        Some("_") => tr.t("misc.unknown")(),
        Some(klass) => t_enum(tr, "class", Some(klass)),
    }
}

/// `pctText`：宿主给了百分比（分母 > 0）写 `n%`，否则「—」（只剩组摘要行在用，表格单元见 [`pct_cell`]）。
fn pct_text(rate: Option<i64>) -> String {
    rate.map_or_else(|| "—".to_owned(), |rate| format!("{rate}%"))
}

/// 表格单元的百分比：宿主给了（分母 > 0）写 `n%`，否则留空。
fn pct_cell(rate: Option<i64>) -> String {
    rate.map(|rate| format!("{rate}%")).unwrap_or_default()
}

/// 选中的组：选中键不在数据里时取第一组（同 TS `find(...) ?? groups[0]`）。
fn pick_group<'a>(m: &'a MulliganSummary, selected: &str) -> Option<&'a MulliganGroupStat> {
    m.groups
        .iter()
        .find(|g| group_key(g) == selected)
        .or_else(|| m.groups.first())
}

/// 下拉的一项。
#[derive(Clone, Debug, PartialEq)]
struct GroupOption {
    value: String,
    label: String,
}

fn group_options(tr: Tr, m: &MulliganSummary) -> Vec<GroupOption> {
    m.groups
        .iter()
        .map(|g| {
            let (deck, opp, n) = (deck_label(tr, g), opp_label(tr, g), g.games.to_string());
            GroupOption {
                value: group_key(g),
                label: tr.fmt(
                    "matches.mulligan.groupOption",
                    &[
                        ("deck", deck.as_str()),
                        ("opp", opp.as_str()),
                        ("n", n.as_str()),
                    ],
                ),
            }
        })
        .collect()
}

/// 组摘要行（`renderGroupLine`）：「n 局 · 胜率 x% · 与云端建议一致 y%（a/b 次决策）」。
fn group_line(tr: Tr, g: &MulliganGroupStat) -> String {
    let (games, rate) = (g.games.to_string(), pct_text(g.win_rate));
    let first = tr.fmt(
        "matches.mulligan.groupLine",
        &[("games", games.as_str()), ("rate", rate.as_str())],
    );
    let advice = if g.advice_n > 0 {
        let (rate, agree, n) = (
            pct_text(g.advice_rate),
            g.advice_agree.to_string(),
            g.advice_n.to_string(),
        );
        tr.fmt(
            "matches.mulligan.adviceLine",
            &[
                ("rate", rate.as_str()),
                ("agree", agree.as_str()),
                ("n", n.as_str()),
            ],
        )
    } else {
        tr.t("matches.mulligan.noAdvice")()
    };
    format!("{first} · {advice}")
}

/// 表格一行的数据（`renderGroupTable`）。
#[derive(Clone, Debug, PartialEq)]
struct CardRowModel {
    card_id: String,
    name: String,
    reliable: bool,
    /// 起手次数 / 留牌率 / 留下时胜率 / 换掉时胜率 / 与建议一致：（文本, 悬停说明）
    nums: [(String, Option<String>); 5],
}

fn card_row(c: &MulliganCardStat) -> CardRowModel {
    let ratio = |a: i64, b: i64| (b > 0).then(|| format!("{a}/{b}"));
    let advice = (pct_cell(c.advice_rate), ratio(c.advice_agree, c.advice_n));
    let name = if c.name.is_empty() {
        c.card_id.clone()
    } else {
        c.name.clone()
    };
    CardRowModel {
        card_id: c.card_id.clone(),
        name,
        reliable: c.reliable,
        nums: [
            (c.offered.to_string(), None),
            (pct_cell(c.keep_rate), ratio(c.kept, c.offered)),
            (pct_cell(c.kept_wr), ratio(c.kept_wins, c.kept_decided)),
            (
                pct_cell(c.replaced_wr),
                ratio(c.replaced_wins, c.replaced_decided),
            ),
            advice,
        ],
    }
}

/// 整卡模型（换组 / 换语言 / 摘要变化时重算）。
#[derive(Clone, Debug, PartialEq)]
struct MulliganModel {
    options: Vec<GroupOption>,
    /// 实际显示的组键（选中键不在数据里时是第一组）
    selected: String,
    line: String,
    reliable: bool,
    min_sample: i64,
    rows: Vec<CardRowModel>,
}

fn mulligan_model(tr: Tr, m: &MulliganSummary, selected: &str) -> Option<MulliganModel> {
    let g = pick_group(m, selected)?;
    Some(MulliganModel {
        options: group_options(tr, m),
        selected: group_key(g),
        line: group_line(tr, g),
        reliable: g.reliable,
        min_sample: m.min_sample,
        rows: g.cards.iter().map(card_row).collect(),
    })
}

/// 「样本不足」标记：○ + 文字（形状通道，§3.8），悬停写样本下限。
fn low_sample_mark(tr: Tr, min_sample: i64) -> impl IntoView {
    let n = min_sample.to_string();
    let tip = tr.fmt("matches.mulligan.lowSampleTip", &[("n", n.as_str())]);
    view! {
        <span class="shape pre sample mulligan-low-sample" data-tip=tip.clone() title=tip>
            {tr.t("matches.mulligan.lowSample")}
        </span>
    }
}

fn row_view(tr: Tr, row: CardRowModel, min_sample: i64) -> impl IntoView {
    let mark = (!row.reliable).then(|| view! { " " {low_sample_mark(tr, min_sample)} });
    // `setTip(nameTd, c.name || c.cardId)`：两者都空时不挂说明
    let name_tip = (!row.name.is_empty()).then(|| row.name.clone());
    let nums = row
        .nums
        .into_iter()
        .map(|(text, tip)| {
            view! {
                <td class="num" data-tip=tip.clone() title=tip>
                    {text}
                </td>
            }
        })
        .map(IntoAny::into_any)
        .collect_view();
    view! {
        <tr data-card-id=row.card_id>
            <td data-tip=name_tip.clone() title=name_tip>
                <span>{row.name}</span>
                {mark}
            </td>
            {nums}
        </tr>
    }
}

/// 留牌统计卡（index.html `#matches-mulligan` 1:1）。
#[component]
pub(crate) fn MulliganStatsCard() -> AnyView {
    let tr = use_app().tr;
    let mc = expect_context::<MatchesCtx>();
    let selected = RwSignal::new(SELECTED.with_borrow(Clone::clone));
    let model = Memo::new(move |_| {
        let sel = selected.get();
        mc.summary.with(|s| {
            s.as_ref()
                .and_then(|s| s.mulligan.as_ref())
                .and_then(|m| mulligan_model(tr, m, &sel))
        })
    });
    // 组不在新数据里时回到第一组：选中键随之改写（同 TS 改写 selectedGroup），并记进底账
    Effect::new(move |_| {
        let shown = model.with(|m| m.as_ref().map(|m| m.selected.clone()));
        if let Some(key) = shown {
            if selected.get_untracked() != key {
                selected.set(key.clone());
            }
            SELECTED.with_borrow_mut(|s| *s = key);
        }
    });
    let on_change = move |ev: web_sys::Event| selected.set(event_target_value(&ev));
    let options = move || {
        model.with(|m| {
            m.as_ref().map(|m| {
                m.options
                    .iter()
                    .map(|o| {
                        let chosen = o.value == m.selected;
                        view! {
                            <option value=o.value.clone() selected=chosen>
                                {o.label.clone()}
                            </option>
                        }
                    })
                    .map(IntoAny::into_any)
                    .collect_view()
            })
        })
    };
    let line = move || {
        model.with(|m| {
            m.as_ref().map(|m| {
                let mark = (!m.reliable).then(|| view! { " " {low_sample_mark(tr, m.min_sample)} });
                view! {
                    <span>{m.line.clone()}</span>
                    {mark}
                }
            })
        })
    };
    let rows = move || {
        model.get().map(|m| {
            let min = m.min_sample;
            m.rows
                .into_iter()
                .map(|r| row_view(tr, r, min))
                .map(IntoAny::into_any)
                .collect_view()
        })
    };
    view! {
        <div
            id="matches-mulligan"
            class="card stats-card matches-mulligan col-12"
            class:hidden=move || model.with(Option::is_none)
        >
            <div class="card-tools">
                <h2 data-i18n="matches.mulligan.title">{tr.t("matches.mulligan.title")}</h2>
                <label class="fb-field">
                    <span class="t-meta t-3" data-i18n="matches.mulligan.group">
                        {tr.t("matches.mulligan.group")}
                    </span>
                    <select id="matches-mulligan-group" on:change=on_change>
                        {options}
                    </select>
                </label>
            </div>
            <p id="matches-mulligan-summary" class="hint">
                {line}
            </p>
            <div class="table-wrap">
                <table id="matches-mulligan-table" class="table mulligan-stats-table">
                    <thead>
                        <tr>
                            <th data-i18n="matches.mulligan.card">{tr.t("matches.mulligan.card")}</th>
                            <th class="num" data-i18n="matches.mulligan.offered">
                                {tr.t("matches.mulligan.offered")}
                            </th>
                            <th class="num" data-i18n="matches.mulligan.keepRate">
                                {tr.t("matches.mulligan.keepRate")}
                            </th>
                            <th class="num" data-i18n="matches.mulligan.keptWr">
                                {tr.t("matches.mulligan.keptWr")}
                            </th>
                            <th class="num" data-i18n="matches.mulligan.replacedWr">
                                {tr.t("matches.mulligan.replacedWr")}
                            </th>
                            <th class="num" data-i18n="matches.mulligan.adviceAgree">
                                {tr.t("matches.mulligan.adviceAgree")}
                            </th>
                        </tr>
                    </thead>
                    <tbody id="matches-mulligan-body">{rows}</tbody>
                </table>
            </div>
            <p class="hint" data-i18n="matches.mulligan.note">{tr.t("matches.mulligan.note")}</p>
        </div>
    }
    .into_any()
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

    fn group(deck_key: &str, opp: Option<&str>, games: i64) -> MulliganGroupStat {
        MulliganGroupStat {
            deck_key: deck_key.to_owned(),
            opp_class: opp.map(str::to_owned),
            games,
            ..MulliganGroupStat::default()
        }
    }

    fn summary(groups: Vec<MulliganGroupStat>) -> MulliganSummary {
        MulliganSummary {
            games: groups.iter().map(|g| g.games).sum(),
            min_sample: 10,
            groups,
        }
    }

    #[test]
    fn groups_fall_back_to_the_first_and_label_like_ts() {
        let tr = tr_with(&[
            ("matches.mulligan.groupOption", "{deck} · {opp}（{n} 局）"),
            ("matches.mulligan.allOpp", "全部对手"),
            ("matches.mulligan.noDeck", "未记录卡组"),
            ("misc.unknown", "未知"),
            ("class.MAGE", "法师"),
        ]);
        let mut named = group("k1", None, 12);
        named.deck_name = Some("快攻法".to_owned());
        let mut by_class = group("k2", Some("MAGE"), 5);
        by_class.my_class = Some("HUNTER".to_owned());
        let s = summary(vec![named, by_class, group("_", Some("_"), 1)]);
        let opts = group_options(tr, &s);
        assert_eq!(
            opts.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(),
            ["k1|*", "k2|MAGE", "_|_"]
        );
        assert_eq!(opts[0].label, "快攻法 · 全部对手（12 局）");
        assert_eq!(opts[1].label, "HUNTER · 法师（5 局）", "缺译回原文");
        assert_eq!(opts[2].label, "未记录卡组 · 未知（1 局）");
        assert_eq!(pick_group(&s, "k2|MAGE").map(|g| g.games), Some(5));
        assert_eq!(
            pick_group(&s, "gone|*").map(|g| g.games),
            Some(12),
            "回到第一组"
        );
        assert_eq!(pick_group(&summary(Vec::new()), ""), None);
    }

    #[test]
    fn group_line_and_rows_match_ts_percentages() {
        let tr = tr_with(&[
            ("matches.mulligan.groupLine", "{games} 局 · 胜率 {rate}"),
            (
                "matches.mulligan.adviceLine",
                "与云端建议一致 {rate}（{agree}/{n} 次决策）",
            ),
            ("matches.mulligan.noAdvice", "没有可对比的云端建议"),
        ]);
        // 百分比按宿主会给的值写死（口径用例在 hm-data `mulligan_rates_match_ts_stats_card`）
        let mut g = group("k", None, 8);
        g.wins = 5;
        g.decided = 8;
        g.win_rate = Some(63);
        assert_eq!(group_line(tr, &g), "8 局 · 胜率 63% · 没有可对比的云端建议");
        g.advice_n = 3;
        g.advice_agree = 2;
        g.advice_rate = Some(67);
        assert_eq!(
            group_line(tr, &g),
            "8 局 · 胜率 63% · 与云端建议一致 67%（2/3 次决策）"
        );
        g.win_rate = None;
        assert!(
            group_line(tr, &g).starts_with("8 局 · 胜率 —"),
            "宿主没给胜率（没有分出胜负）：写「—」"
        );
        let row = card_row(&MulliganCardStat {
            card_id: "CS2_029".to_owned(),
            name: String::new(),
            offered: 4,
            kept: 3,
            kept_wins: 2,
            kept_decided: 3,
            replaced_wins: 0,
            replaced_decided: 0,
            advice_n: 0,
            advice_agree: 0,
            reliable: false,
            keep_rate: Some(75),
            kept_wr: Some(67),
            replaced_wr: None,
            advice_rate: None,
        });
        assert_eq!(row.name, "CS2_029", "无名回退 cardId");
        assert_eq!(
            row.nums.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
            ["4", "75%", "67%", "", ""],
            "没有数值的格子留空"
        );
        assert_eq!(row.nums[1].1.as_deref(), Some("3/4"));
        assert_eq!(row.nums[3].1, None, "分母 0 不写比值说明");
        assert_eq!(row.nums[4].1, None, "没有建议不写说明");
    }
}
