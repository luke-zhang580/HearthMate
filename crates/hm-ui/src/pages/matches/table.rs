//! 明细表卡 `#matches-table-card`（对照 `appMatches.ts` 的 `renderMatchesChrome` 表格段 / `buildMatchRow` /
//! `toggleMatchExpand` / `renderMatchesEmpty`、`appMatches/paging.ts`、`ui.ts` 的骨架行）。
//!
//! 表体按「记录键 + 行指针」做键控 diff（`For`）：展开 / 折叠只插拔那一行的明细行、「加载更早」只追加
//! （U5）、内容没变的行不重建——TS 为此写的整表指纹（`fingerprint.ts`）与「笔记编辑中跳过重建」在这里由
//! 细粒度信号直接承担。切语言时每行的文字整体重画（同 TS 指纹含 lang）。
//!
//! 宿主已按筛选过滤分页（`get-match-page` 带十键筛选），前端不再二次筛（TS `filteredMatches` 的本地复筛随之
//! 去掉；口径源本来就是宿主 `MatchFilter`）。

use std::sync::Arc;

use hm_contract::ipc::MatchPageRow;
use leptos::prelude::*;
use leptos::task::spawn_local;
use wasm_bindgen::JsCast;

use super::store::{book, can_load_older, is_bg_type, is_duo_type, row_key, sto, Row, CACHE_MAX};
use super::{board_replay, detail, fetch, filters, metrics, replay, Env, MatchQuery};
use crate::i18n::Tr;
use crate::pages::{fmt_time, icon, t_enum};

/// 加载骨架的行数（`fillSkeletonRows` 缺省 5 行 × 表头七列）。
const SKELETON_ROWS: usize = 5;
const SKELETON_COLS: usize = 7;

const COLUMN_KEYS: [&str; 7] = [
    "matches.time",
    "matches.mode",
    "matches.my",
    "matches.opp",
    "matches.result",
    "matches.turns",
    "matches.duration",
];

fn column_display(index: usize) -> Option<&'static str> {
    sto(|s| (s.hidden_columns.get() & (1 << index) != 0).then_some("none"))
}

pub(super) fn visible_columns() -> u32 {
    sto(|s| 7 - s.hidden_columns.get().count_ones())
}

fn table_controls(env: Env) -> AnyView {
    use hm_contract::match_sort::MatchSort;
    let sort_options = MatchSort::ALL.into_iter().zip([
        "matches.sort.newest", "matches.sort.oldest", "matches.sort.longest",
        "matches.sort.shortest", "matches.sort.mostTurns", "matches.sort.fewestTurns",
    ]).map(|(sort, key)| {
        view! { <option value=sort.as_str() selected=move || sto(|s| s.query.with(|q| q.sort == sort))>{env.tr.t(key)}</option> }.into_any()
    }).collect_view();
    let columns = [1, 2, 3, 5, 6].into_iter().map(|index| {
        view! {
            <label class="checkline">
                <input type="checkbox" data-match-column=index.to_string()
                    prop:checked=move || column_display(index).is_none()
                    on:change=move |_| sto(|s| s.hidden_columns.update(|hidden| *hidden ^= 1 << index))/>
                {env.tr.t(COLUMN_KEYS[index])}
            </label>
        }.into_any()
    }).collect_view();
    view! {
        <div class="filter-bar match-table-controls">
            <label class="fb-field">
                <span>{env.tr.t("matches.sortLabel")}</span>
                <select id="matches-sort" prop:value=move || sto(|s| s.query.with(|q| q.sort.as_str()))
                    on:change=move |ev| {
                        let sort = MatchSort::from_key(&event_target::<web_sys::HtmlSelectElement>(&ev).value());
                        sto(|s| s.query.update(|q| q.sort = sort));
                        fetch::bump(env.ctx);
                    }>{sort_options}</select>
            </label>
            <details class="match-columns">
                <summary>{env.tr.t("matches.columns")}</summary>
                <div class="filter-bar">{columns}</div>
            </details>
        </div>
    }.into_any()
}

/* ───────────────────────── 纯函数：单元格文案 ───────────────────────── */

/// 时长：mm:ss，满小时 hh:mm:ss，分钟也补零（`formatPaddedMmSs`）。
fn fmt_duration(sec: i64) -> String {
    let n = sec.max(0);
    let (h, m, s) = (n / 3600, (n % 3600) / 60, n % 60);
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

/// 对手列：战棋写「大厅」；构筑写职业 +（BattleTag `#` 前的名字）。
fn opp_text(tr: Tr, m: &MatchPageRow, is_bg: bool) -> String {
    if is_bg {
        return tr.get("matches.bgLobby");
    }
    let class = t_enum(tr, "class", m.opp_class.as_deref());
    match m.opp_name.as_deref().filter(|n| !n.is_empty()) {
        Some(name) => format!("{class} ({})", name.split('#').next().unwrap_or_default()),
        None => class,
    }
}

/// 结果列（§3.6 永远带字）：（类, 第 1 名加星, 文案）。战棋写名次，Duo 以前二为胜（IR-B-06）。
fn result_cell(tr: Tr, m: &MatchPageRow, is_bg: bool) -> (&'static str, bool, String) {
    if let Some(place) = m.bg_place.filter(|_| is_bg) {
        let win_cut = if is_duo_type(m.game_type.as_deref()) {
            2
        } else {
            4
        };
        let class = if place <= win_cut {
            "res-win"
        } else {
            "res-loss"
        };
        let n = place.to_string();
        return (
            class,
            place == 1,
            tr.fmt("matches.bgPlace", &[("n", n.as_str())]),
        );
    }
    let class = match m.result.as_str() {
        "WON" => "res-win",
        "LOST" => "res-loss",
        _ => "res-tie",
    };
    (class, false, t_enum(tr, "result", Some(m.result.as_str())))
}

/// 一局的摘要（首页「上一局 / 最近对局」与本表同一口径）。
pub(crate) struct MatchCells {
    /// 我方：构筑写职业，战棋写英雄名
    pub(crate) mine: String,
    /// 我方职业（战棋没有）
    pub(crate) mine_class: Option<String>,
    pub(crate) opp: String,
    pub(crate) opp_class: Option<String>,
    pub(crate) mode: String,
    pub(crate) result_class: &'static str,
    pub(crate) result_text: String,
    /// 没记录时长时为空
    pub(crate) duration: String,
}

pub(crate) fn match_cells(tr: Tr, m: &MatchPageRow) -> MatchCells {
    let is_bg = is_bg_type(m.game_type.as_deref());
    let mine = match m.bg_hero_name.as_deref().filter(|n| is_bg && !n.is_empty()) {
        Some(name) => name.to_owned(),
        None => t_enum(tr, "class", m.my_class.as_deref()),
    };
    let class_of = |k: &Option<String>| k.clone().filter(|k| !is_bg && !k.is_empty());
    let (result_class, _, result_text) = result_cell(tr, m, is_bg);
    MatchCells {
        mine,
        mine_class: class_of(&m.my_class),
        opp: opp_text(tr, m, is_bg),
        opp_class: class_of(&m.opp_class),
        mode: t_enum(tr, "gt", m.game_type.as_deref()),
        result_class,
        result_text,
        duration: if m.duration_sec > 0 {
            fmt_duration(m.duration_sec)
        } else {
            String::new()
        },
    }
}

/// 表上方「显示最近 n 场 / 共 m 场」（`#matches-cap`）：截到显示上限或宿主还有更早记录时出；缓存到上限后
/// 补「已达缓存上限」。`summary_total` = 摘要的非战棋局数 + 战棋局数（截断提示数的是表格行，含战棋）。
fn cap_text(
    tr: Tr,
    rows: usize,
    limit: usize,
    total: i64,
    summary_total: Option<i64>,
) -> Option<String> {
    let behind = (rows as i64) < total;
    if rows <= limit && !behind {
        return None;
    }
    let cap_total = summary_total.unwrap_or_else(|| (rows as i64).max(total));
    let (n, all) = (rows.min(limit).to_string(), cap_total.to_string());
    let text = tr.fmt_plural(
        "matches.showingRows",
        cap_total,
        &[("n", n.as_str()), ("total", all.as_str())],
    );
    if behind && !can_load_older(rows, total) {
        let max = CACHE_MAX.to_string();
        let full = tr.fmt("matches.cacheFull", &[("n", max.as_str())]);
        Some(format!("{text} · {full}"))
    } else {
        Some(text)
    }
}

/* ───────────────────────── 行 ───────────────────────── */

/// 展开 / 折叠一行（`toggleMatchExpand`）：折叠即停它的播放、删游标（R-10）；逐回合复盘的 VM 不随折叠删
/// （重开仍停在原回合），交给复盘缓存按上限回收（审阅 A07）。
fn toggle_expand(key: &str) {
    let open = sto(|s| s.expanded.with_untracked(|e| e.contains(key)));
    if !open {
        sto(|s| {
            s.expanded.update(|e| {
                e.insert(key.to_owned());
            });
        });
        return;
    }
    sto(|s| {
        s.expanded.update(|e| {
            e.remove(key);
        });
    });
    if sto(|s| s.playing.with_untracked(|p| p.as_deref() == Some(key))) {
        replay::stop_play();
    }
    sto(|s| s.steps.update(|v| replay::drop_step(v, key)));
    book(|b| {
        if b.replay_focus == key {
            b.replay_focus.clear();
        }
    });
    sto(|s| {
        s.details.update(|d| {
            d.remove(key);
        })
    });
    board_replay::trim_cache();
}

/// 一行的七格（`buildMatchRow`）。在依赖语言的闭包里调用：切语言整行重画。
fn row_cells(tr: Tr, lang: &str, row: &Row, has_note: Memo<bool>) -> impl IntoView {
    let m = row.as_ref();
    let is_bg = is_bg_type(m.game_type.as_deref());
    let time = fmt_time(lang, m.ts);
    let mode = t_enum(tr, "gt", m.game_type.as_deref());
    // IR-H2-04：战棋局没有职业，「我方」列写英雄名
    let mine = match m.bg_hero_name.as_deref().filter(|n| is_bg && !n.is_empty()) {
        Some(name) => name.to_owned(),
        None => t_enum(tr, "class", m.my_class.as_deref()),
    };
    let opp = opp_text(tr, m, is_bg);
    // 战棋英雄大图键：宿主 `bgHeroBaseId`（r10 补缺，已去 `_SKIN_*`；非战棋 / 没有英雄时缺省）
    let hero = if is_bg {
        row.bg_hero_base_id.clone().unwrap_or_default()
    } else {
        String::new()
    };
    let (result_class, star, result_text) = result_cell(tr, m, is_bg);
    let duration = if m.duration_sec != 0 {
        fmt_duration(m.duration_sec)
    } else {
        "—".to_owned()
    };
    let turns = m.turns.to_string();
    let note_tip = tr.get("matches.hasNote");
    // IR2-D-14：战棋局「我方」格悬停出英雄大图（格上 data-card-id）；其余挂「截断才出」的 tip（IR2-E-24）
    let mine_cell = if hero.is_empty() {
        let tip = mine.clone();
        view! { <td style:display=move || column_display(2) data-tip=tip.clone() title=tip data-tip-overflow="">{mine}</td> }.into_any()
    } else {
        view! { <td style:display=move || column_display(2) data-card-id=hero>{mine}</td> }
            .into_any()
    };
    let (mode_tip, opp_tip) = (mode.clone(), opp.clone());
    view! {
        // NEW-ui-css-02：时间与笔记标记放进弹性容器，放不下只截时间文字，标记恒在
        <td>
            <span class="match-time-cell">
                <span class="match-time">{time}</span>
                <span
                    class="match-note-mark"
                    data-tip=note_tip.clone()
                    title=note_tip
                    style:display=move || (!has_note.get()).then_some("none")
                >
                    {icon("i-note", "ic sm")}
                </span>
            </span>
        </td>
        <td style:display=move || column_display(1) data-tip=mode_tip.clone() title=mode_tip data-tip-overflow="">
            {mode}
        </td>
        {mine_cell}
        <td style:display=move || column_display(3) data-tip=opp_tip.clone() title=opp_tip>
            {opp}
        </td>
        <td class=result_class>{star.then(|| icon("i-star-f", "ic sm"))}{result_text}</td>
        <td style:display=move || column_display(5)>{turns}</td>
        <td style:display=move || column_display(6)>{duration}</td>
    }
}

/// 一行对局 + 展开时紧跟的明细行。不挂 role=button（UI-17）：行保持 row 语义，可展开性由 aria-expanded
/// 表达，Enter / 空格由 keydown 接管。
fn row_view(env: Env, row: Row) -> impl IntoView {
    let key = row_key(&row);
    let k_open = key.clone();
    let open = Memo::new(move |_| sto(|s| s.expanded.with(|e| e.contains(&k_open))));
    let (k_note, r_note) = (key.clone(), row.clone());
    let has_note = Memo::new(move |_| {
        sto(|s| {
            s.notes.with(|n| {
                n.get(&k_note)
                    .map(|v| !v.trim().is_empty())
                    .unwrap_or(r_note.has_note)
            })
        })
    });
    let r_cells = row.clone();
    let cells = move || {
        let lang = env.lang.get();
        row_cells(env.tr, &lang, &r_cells, has_note)
    };
    let k_click = key.clone();
    let k_key = key.clone();
    let on_keydown = move |ev: web_sys::KeyboardEvent| {
        let k = ev.key();
        if k != "Enter" && k != " " {
            return;
        }
        let interactive = ev
            .target()
            .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
            .and_then(|el| {
                el.closest("button, a, input, textarea, select")
                    .ok()
                    .flatten()
            })
            .is_some();
        if interactive {
            return;
        }
        ev.prevent_default();
        toggle_expand(&k_key);
    };
    let (k_detail, r_detail) = (key.clone(), row);
    let detail = move || {
        if !open.get() {
            return None;
        }
        // 切语言时明细行整块重画（同 TS 整表指纹含 lang）
        env.lang.track();
        let _dict = env.tr.get("matches.note");
        let (row, key) = (r_detail.clone(), k_detail.clone());
        Some(untrack(move || detail::detail_row(env, row, key)))
    };
    view! {
        <tr
            class="match-row"
            class:has-note=move || has_note.get()
            class:expanded=move || open.get()
            data-match-key=key
            tabindex="0"
            aria-expanded=move || if open.get() { "true" } else { "false" }
            on:click=move |_| toggle_expand(&k_click)
            on:keydown=on_keydown
        >
            {cells}
        </tr>
        {detail}
    }
}

/* ───────────────────────── 表卡 ───────────────────────── */

fn skeleton_rows() -> impl IntoView {
    (0..SKELETON_ROWS)
        .map(|_| {
            let cells = (0..SKELETON_COLS)
                .map(|index| {
                    view! {
                        <td style:display=move || column_display(index)>
                            <span class="skel"></span>
                        </td>
                    }
                })
                .map(IntoAny::into_any)
                .collect_view();
            view! { <tr class="skel-tr" aria-hidden="true">{cells}</tr> }
        })
        .map(IntoAny::into_any)
        .collect_view()
}

/// 空态：三份 `data-variant` 按「拉取失败 / 有没有筛选」切换（§5.5、IR-E-14）。
fn empty_state(env: Env, has_rows: impl Fn() -> bool + Copy + Send + 'static) -> impl IntoView {
    let tr = env.tr;
    let ctx = env.ctx;
    let loading = move || sto(|s| s.loading.get());
    let failed = move || sto(|s| s.load_error.get()) && !has_rows();
    // 缓存里有记录却筛没了，或十个控件里还有值——都归「筛选筛空了」那一份
    let by_filter = move || env.m.query.with(MatchQuery::any_active) || has_rows();
    view! {
        <div
            id="matches-empty"
            class="matches-empty"
            style:display=move || (has_rows() || loading()).then_some("none")
        >
            <div
                class="empty-state"
                class:hidden=move || failed() || !by_filter()
                data-variant="filtered"
            >
                {icon("i-filter", "ic")}
                <div class="title" data-i18n="matches.empty.filtered">
                    {tr.t("matches.empty.filtered")}
                </div>
                <div class="btn-row">
                    <button
                        type="button"
                        id="btn-matches-empty-clear"
                        class="btn secondary"
                        on:click=move |_| filters::clear_filters(ctx)
                    >
                        {icon("i-reset", "ic")}
                        <span data-i18n="matches.clearFilters">{tr.t("matches.clearFilters")}</span>
                    </button>
                </div>
            </div>
            <div
                class="empty-state"
                class:hidden=move || failed() || by_filter()
                data-variant="none"
            >
                {icon("i-matches", "ic")}
                <div class="title" data-i18n="matches.empty.none">{tr.t("matches.empty.none")}</div>
                <div class="desc" data-i18n="matches.empty.noneDesc">
                    {tr.t("matches.empty.noneDesc")}
                </div>
            </div>
            <div class="empty-state" class:hidden=move || !failed() data-variant="error">
                {icon("i-err-f", "ic")}
                <div class="title" data-i18n="matches.empty.loadFailed">
                    {tr.t("matches.empty.loadFailed")}
                </div>
                <div class="desc" data-i18n="matches.empty.loadFailedDesc">
                    {tr.t("matches.empty.loadFailedDesc")}
                </div>
                <div class="btn-row">
                    <button
                        type="button"
                        id="btn-matches-empty-retry"
                        class="btn secondary"
                        on:click=move |_| fetch::retry_now(ctx)
                    >
                        {icon("i-refresh", "ic")}
                        <span data-i18n="act.retry">{tr.t("act.retry")}</span>
                    </button>
                </div>
            </div>
        </div>
    }
}

/// 七个表头（index.html `#matches-table thead`）。
fn table_head(tr: Tr) -> impl IntoView {
    COLUMN_KEYS
    .into_iter()
    .enumerate()
    .map(|(index, key)| view! { <th scope="col" style:display=move || column_display(index) data-i18n=key>{tr.t(key)}</th> })
    .map(IntoAny::into_any)
    .collect_view()
}

/// `#matches-table-card` 整卡。
pub(super) fn table_card(env: Env) -> impl IntoView {
    let tr = env.tr;
    let ctx = env.ctx;
    let has_rows = move || sto(|s| s.rows.with(|r| !r.is_empty()));
    let loading = move || sto(|s| s.loading.get());
    // 筛选变更在途：先出骨架，不闪空态（§5.5 加载态）
    let skeleton_on = move || loading() && !has_rows();
    let cap = Memo::new(move |_| {
        if skeleton_on() {
            return None;
        }
        let (rows, limit, total) = sto(|s| {
            (
                s.rows.with(|r| r.len()),
                s.display_limit.get(),
                s.total.get(),
            )
        });
        let summary_total = env
            .m
            .summary
            .with(|s| s.as_deref().map(|s| s.total + metrics::bg_games(s)));
        cap_text(tr, rows, limit, total, summary_total)
    });
    // 「加载更早」：本地还有未显示的，或宿主还有更早且缓存未达上限（D-10）
    let more_hidden = move || {
        let (rows, limit, total) = sto(|s| {
            (
                s.rows.with(|r| r.len()),
                s.display_limit.get(),
                s.total.get(),
            )
        });
        rows <= limit && !can_load_older(rows, total)
    };
    let more_busy = RwSignal::new(false);
    let on_more = move |_| {
        if more_busy.get_untracked() {
            return;
        }
        more_busy.set(true);
        spawn_local(async move {
            fetch::load_older(ctx, tr).await;
            more_busy.set(false);
        });
    };
    // 新 → 旧，截到显示上限
    let shown = move || {
        sto(|s| {
            let limit = s.display_limit.get();
            s.rows
                .with(|r| r.iter().rev().take(limit).cloned().collect::<Vec<Row>>())
        })
    };
    view! {
        <div class="card col-12" id="matches-table-card" class:is-loading=loading>
            <div class="card-tools">
                <h2 data-i18n="matches.title">{tr.t("matches.title")}</h2>
                <p id="matches-cap" class="hint" class:hidden=move || cap.with(Option::is_none)>
                    {move || cap.get().unwrap_or_default()}
                </p>
            </div>
            {table_controls(env)}
            <p
                id="matches-click-hint"
                class="hint"
                data-i18n="matches.clickHint"
                style:display=move || (!has_rows()).then_some("none")
            >
                {tr.t("matches.clickHint")}
            </p>
            <div class="table-wrap">
                <div class="table-scroll">
                    <table
                        id="matches-table"
                        class="table"
                        class:is-loading=loading
                        style:display=move || (!(has_rows() || loading())).then_some("none")
                    >
                        <thead>
                            <tr>{table_head(tr)}</tr>
                        </thead>
                        <tbody id="matches-body">
                            {move || skeleton_on().then(skeleton_rows)}
                            <For
                                each=shown
                                key=|row: &Row| (row_key(row), Arc::as_ptr(row) as usize)
                                children=move |row: Row| untrack(move || row_view(env, row).into_any())
                            />
                        </tbody>
                    </table>
                </div>
            </div>
            <button
                type="button"
                id="btn-matches-more"
                class="btn ghost"
                class:hidden=more_hidden
                class:is-loading=move || more_busy.get()
                disabled=move || more_busy.get()
                on:click=on_more
            >
                {icon("i-chevron-down", "ic")}
                <span>{move || env.m.query.with(|q| tr.get(if q.sort.is_default() { "matches.loadOlder" } else { "matches.loadMore" }))}</span>
            </button>
            {empty_state(env, has_rows)}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::i18n::I18n;

    fn tr() -> Tr {
        let tr = Tr::default();
        let dict: HashMap<String, String> = [
            ("matches.bgLobby", "大厅"),
            ("class.MAGE", "法师"),
            ("result.WON", "胜"),
            ("matches.bgPlace", "第 {n} 名"),
            ("matches.showingRows", "显示 {n} / {total}"),
            ("matches.cacheFull", "缓存上限 {n}"),
        ]
        .iter()
        .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
        .collect();
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    #[test]
    fn duration_pads_like_ts() {
        assert_eq!(fmt_duration(65), "01:05");
        assert_eq!(fmt_duration(3725), "01:02:05");
        assert_eq!(fmt_duration(-4), "00:00");
    }

    #[test]
    fn opp_and_result_cells() {
        let tr = tr();
        let m = MatchPageRow {
            opp_class: Some("MAGE".into()),
            opp_name: Some("Bob#1234".into()),
            result: "WON".into(),
            ..MatchPageRow::default()
        };
        assert_eq!(opp_text(tr, &m, false), "法师 (Bob)");
        assert_eq!(opp_text(tr, &m, true), "大厅");
        assert_eq!(
            result_cell(tr, &m, false),
            ("res-win", false, "胜".to_owned())
        );
        let duo = MatchPageRow {
            game_type: Some("GT_BATTLEGROUNDS_DUO".into()),
            bg_place: Some(3),
            ..MatchPageRow::default()
        };
        assert_eq!(
            result_cell(tr, &duo, true),
            ("res-loss", false, "第 3 名".to_owned()),
            "Duo 以前二为胜（IR-B-06）"
        );
        let solo = MatchPageRow {
            game_type: Some("GT_BATTLEGROUNDS".into()),
            bg_place: Some(1),
            ..MatchPageRow::default()
        };
        assert!(result_cell(tr, &solo, true).1, "第 1 名加星");
    }

    #[test]
    fn cap_text_follows_ts() {
        let tr = tr();
        assert_eq!(cap_text(tr, 120, 200, 120, Some(120)), None);
        assert_eq!(
            cap_text(tr, 200, 200, 900, Some(950)).as_deref(),
            Some("显示 200 / 950")
        );
        assert_eq!(
            cap_text(tr, 400, 200, 400, None).as_deref(),
            Some("显示 200 / 400")
        );
        assert_eq!(
            cap_text(tr, 2000, 2200, 2600, Some(2600)).as_deref(),
            Some("显示 2000 / 2600 · 缓存上限 2000")
        );
    }
}
