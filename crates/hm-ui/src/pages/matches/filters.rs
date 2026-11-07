//! 筛选卡（index.html 的 `.card > .filter-bar.matches-filters`；对照 `appMatches/filters.ts` 的
//! `refreshMatchFilters`、`appMatches.ts` 的 `bindMatchesEvents` / `syncFilterMoreLabel`、`ui.ts` 的
//! `clearMatchFilterControls`）。
//!
//! - 五个 facet 下拉（模式 / 我方职业 / 对手职业 / 赛制 / 月份）的选项读宿主 `summary.filterOptions`
//!   （「全集 ∪ 选中值」，宿主算好）；筛选刚变、新摘要未到时沿用上一份，当前值不在里面就补进去（R-05）；
//! - 结果 / 先后手 / 时长 / 段位是固定选项；
//! - 对手名 / 笔记两个文本框去抖 280 ms、Enter 立即生效（R-21）；
//! - 「含归档」是统计范围：不进 `query`、「清除筛选」不动它（D4）。
//!
//! 任何一项变化都走 [`bump_filters`] → [`fetch::bump`]（清缓存、骨架、分页与摘要并行重拉）：同 TS `bumpMatchFilters`
//! 读 DOM 当前值，没提交的文本筛选随这一次一起生效（NEW-hmui-b2-05）。

use std::cell::RefCell;
use std::thread::LocalKey;
use std::time::Duration;

use leptos::prelude::*;

use super::fetch;
use super::store::{options_keeping, sto, PageStore, QField};
use super::{Env, MatchQuery};
use crate::app::AppCtx;
use crate::i18n::Tr;
use crate::pages::{icon, t_enum};

/// 文本筛选去抖（R-21）。
const TEXT_DEBOUNCE_MS: u64 = 280;

thread_local! {
    static OPP_TIMER: RefCell<Option<crate::timers::Timer>> = const { RefCell::new(None) };
    static NOTE_TIMER: RefCell<Option<crate::timers::Timer>> = const { RefCell::new(None) };
}

/// 下拉一项：（值, 文案）。
type Opt = (String, String);

/// 固定选项的下拉。
fn static_opts(tr: Tr, field: QField) -> Vec<Opt> {
    let pairs: &[(&str, &str)] = match field {
        QField::Result => &[
            ("", "matches.filter.all"),
            ("WON", "matches.filter.won"),
            ("LOST", "matches.filter.lost"),
            ("TIED", "matches.filter.tied"),
        ],
        QField::CoinPlay => &[
            ("", "matches.filter.all"),
            ("play", "matches.filter.play"),
            ("coin", "matches.filter.coin"),
        ],
        QField::RankTier => &[
            ("", "matches.filter.all"),
            ("bronze", "rank.bronze"),
            ("silver", "rank.silver"),
            ("gold", "rank.gold"),
            ("platinum", "rank.platinum"),
            ("diamond", "rank.diamond"),
            ("legend", "matches.filter.legend"),
            ("unknown", "matches.filter.unknownRank"),
        ],
        _ => &[
            ("", "matches.filter.all"),
            ("short", "matches.filter.durShort"),
            ("mid", "matches.filter.durMid"),
            ("long", "matches.filter.durLong"),
        ],
    };
    pairs
        .iter()
        .map(|(value, key)| ((*value).to_owned(), tr.get(key)))
        .collect()
}

/// facet 下拉：「全部」+ 宿主选项（保留当前选中值）；模式 / 职业 / 赛制按枚举取词，月份原样。
fn facet_opts(tr: Tr, field: QField, selected: &str) -> Vec<Opt> {
    let base = sto(|s| {
        s.facets.with(|f| {
            f.as_ref()
                .map(|f| match field {
                    QField::GameType => f.game_types.clone(),
                    QField::MyClass => f.my_classes.clone(),
                    QField::OppClass => f.opp_classes.clone(),
                    QField::FormatType => f.format_types.clone(),
                    _ => f.months.clone(),
                })
                .unwrap_or_default()
        })
    });
    let prefix = match field {
        QField::GameType => Some("gt"),
        QField::MyClass | QField::OppClass => Some("class"),
        QField::FormatType => Some("ft"),
        _ => None,
    };
    let mut out = vec![(String::new(), tr.get("matches.filter.all"))];
    out.extend(options_keeping(&base, selected).into_iter().map(|value| {
        let label = match prefix {
            Some(p) => t_enum(tr, p, Some(value.as_str())),
            None => value.clone(),
        };
        (value, label)
    }));
    out
}

/// 一个下拉筛选（`label.fb-field > span + select`）。
fn filter_select(
    env: Env,
    id: &'static str,
    label_key: &'static str,
    field: QField,
) -> impl IntoView {
    let tr = env.tr;
    let current = move || sto(|s| s.query.with(|q| q.get(field).to_owned()));
    let options = move || {
        let selected = current();
        let opts = match field {
            QField::Result | QField::CoinPlay | QField::Duration | QField::RankTier => {
                static_opts(tr, field)
            }
            _ => facet_opts(tr, field, &selected),
        };
        opts.into_iter()
            .map(|(value, label)| {
                let picked = value == selected;
                view! { <option value=value selected=picked>{label}</option> }
            })
            .map(IntoAny::into_any)
            .collect_view()
    };
    let on_change = move |ev: web_sys::Event| {
        let value = event_target::<web_sys::HtmlSelectElement>(&ev).value();
        sto(|s| s.query.update(|q| q.set(field, value)));
        bump_filters(env.ctx);
    };
    view! {
        <label class="fb-field">
            <span class="t-meta t-3" data-i18n=label_key>{tr.t(label_key)}</span>
            <select id=id prop:value=current on:change=on_change>{options}</select>
        </label>
    }
}

/* ───────────────────────── 文本筛选（去抖） ───────────────────────── */

fn text_signal(s: &PageStore, field: QField) -> &ArcRwSignal<String> {
    if field == QField::Note {
        &s.note_text
    } else {
        &s.opp_text
    }
}

fn timer_slot(field: QField) -> &'static LocalKey<RefCell<Option<crate::timers::Timer>>> {
    if field == QField::Note {
        &NOTE_TIMER
    } else {
        &OPP_TIMER
    }
}

fn clear_text_timer(field: QField) {
    timer_slot(field).with_borrow_mut(|slot| {
        if let Some(handle) = slot.take() {
            handle.clear();
        }
    });
}

/// 两个文本框的当前文字（去首尾空白，同 TS `value.trim()`）并进 `query`；没变就不通知。返回是否改了。
fn sync_text_query() -> bool {
    let (opp, note, mut next) = sto(|s| {
        (
            s.opp_text.get_untracked(),
            s.note_text.get_untracked(),
            s.query.get_untracked(),
        )
    });
    next.set(QField::OppName, opp.trim().to_owned());
    next.set(QField::Note, note.trim().to_owned());
    sto(|s| {
        let changed = s.query.with_untracked(|q| *q != next);
        if changed {
            s.query.set(next);
        }
        changed
    })
}

/// 筛选变更的统一入口（TS `bumpMatchFilters` 每次读 DOM 当前值）：撤掉两个文本框的去抖计时，把它们的当前文字
/// 一并并进 `query`，再 [`fetch::bump`]——文本没提交时改下拉 / 勾「含归档」只拉一轮（NEW-hmui-b2-05：此前先按旧
/// 文字 bump，280 ms 后文字再 bump 一轮，分页 / 摘要 / 矩阵各多一次请求；TS 也会在去抖到点时多发一轮同键请求，
/// 这里撤掉计时一并省了）。
fn bump_filters(ctx: AppCtx) {
    clear_text_timer(QField::OppName);
    clear_text_timer(QField::Note);
    sync_text_query();
    fetch::bump(ctx);
}

fn schedule_text_fire(ctx: AppCtx, field: QField) {
    clear_text_timer(field);
    let handle = crate::timers::timeout(
        move || {
            timer_slot(field).with_borrow_mut(|slot| *slot = None);
            // 提交文本框：与下拉同走 bump_filters，另一个文本框没提交的文字也一并生效
            bump_filters(ctx);
        },
        Duration::from_millis(TEXT_DEBOUNCE_MS),
    );
    if let Some(handle) = handle {
        timer_slot(field).with_borrow_mut(|slot| *slot = Some(handle));
    }
}

/// 对手名 / 笔记文本框（`input[type=search]`）。
fn text_filter(
    env: Env,
    id: &'static str,
    label_key: &'static str,
    placeholder_key: &'static str,
    field: QField,
) -> impl IntoView {
    let tr = env.tr;
    let ctx = env.ctx;
    let on_input = move |ev: web_sys::Event| {
        let text = event_target_value(&ev);
        sto(|s| text_signal(s, field).set(text));
        schedule_text_fire(ctx, field);
    };
    let on_keydown = move |ev: web_sys::KeyboardEvent| {
        if ev.key() != "Enter" {
            return;
        }
        clear_text_timer(field);
        bump_filters(ctx);
    };
    view! {
        <label class="fb-field">
            <span class="t-meta t-3" data-i18n=label_key>{tr.t(label_key)}</span>
            <input
                id=id
                type="search"
                autocomplete="off"
                spellcheck="false"
                data-i18n-placeholder=placeholder_key
                placeholder=tr.t(placeholder_key)
                prop:value=move || sto(|s| text_signal(s, field).get())
                on:input=on_input
                on:keydown=on_keydown
            />
        </label>
    }
}

/// 清除筛选：控件置空并重拉；没有可清的就不动（页头 ghost 与空态里的那颗共用）。
pub(super) fn clear_filters(ctx: AppCtx) {
    let dirty = sto(|s| {
        s.query.with_untracked(MatchQuery::any_active)
            || s.opp_text.with_untracked(|t| !t.is_empty())
            || s.note_text.with_untracked(|t| !t.is_empty())
    });
    if !dirty {
        return;
    }
    clear_text_timer(QField::OppName);
    clear_text_timer(QField::Note);
    sto(|s| {
        let sort = s.query.with_untracked(|q| q.sort);
        s.query.set(MatchQuery {
            sort,
            ..MatchQuery::default()
        });
        s.opp_text.set(String::new());
        s.note_text.set(String::new());
    });
    bump_filters(ctx);
}

/// 「含归档」勾选 + 归档局数（D4；勾上后宿主不再回报，沿用上一次的数）。
fn archived_toggle(env: Env) -> impl IntoView {
    let tr = env.tr;
    let count = move || {
        sto(|s| s.archived.get())
            .filter(|n| *n != 0)
            .map(|n| tr.fmt("matches.archivedCount", &[("n", n.to_string().as_str())]))
            .unwrap_or_default()
    };
    let on_change = move |ev: web_sys::Event| {
        env.m.include_archived.set(event_target_checked(&ev));
        bump_filters(env.ctx);
    };
    view! {
        <label class="fb-field fb-check">
            <span class="t-meta t-3" data-i18n="matches.filter.includeArchived">
                {tr.t("matches.filter.includeArchived")}
            </span>
            <span class="fb-check-row">
                <input
                    id="match-filter-archived"
                    type="checkbox"
                    prop:checked=move || env.m.include_archived.get()
                    on:change=on_change
                />
                <span class="hint" id="matches-archived-count">{count}</span>
            </span>
        </label>
    }
}

/// 筛选卡整块。
pub(super) fn filter_card(env: Env) -> impl IntoView {
    let tr = env.tr;
    let open = move || sto(|s| s.more_open.get());
    let more_label = move || {
        let n = env.m.query.with(MatchQuery::more_active_count).to_string();
        tr.fmt("matches.filterMore", &[("n", n.as_str())])
    };
    view! {
        <div class="card col-12">
            <div class="filter-bar matches-filters">
                {filter_select(env, "match-filter-mode", "matches.filter.mode", QField::GameType)}
                {filter_select(env, "match-filter-class", "matches.filter.myClass", QField::MyClass)}
                {filter_select(
                    env,
                    "match-filter-oppclass",
                    "matches.filter.oppClass",
                    QField::OppClass,
                )}
                {filter_select(env, "match-filter-result", "matches.filter.result", QField::Result)}
                <div class="fb-actions">
                    <button
                        type="button"
                        id="btn-filter-more"
                        class="btn secondary"
                        aria-expanded=move || if open() { "true" } else { "false" }
                        on:click=move |_| sto(|s| s.more_open.update(|o| *o = !*o))
                    >
                        {icon("i-filter", "ic")}
                        <span data-i18n="matches.filterMore">{more_label}</span>
                    </button>
                    <button
                        type="button"
                        id="btn-filter-clear"
                        class="btn ghost"
                        on:click=move |_| clear_filters(env.ctx)
                    >
                        {icon("i-reset", "ic")}
                        <span data-i18n="matches.clearFilters">{tr.t("matches.clearFilters")}</span>
                    </button>
                </div>
                <div class="filter-bar filter-bar-more" class:hidden=move || !open()>
                    {filter_select(
                        env,
                        "match-filter-format",
                        "matches.filter.format",
                        QField::FormatType,
                    )}
                    {filter_select(env, "match-filter-month", "matches.filter.month", QField::Month)}
                    {filter_select(env, "match-filter-rank", "matches.filter.rank", QField::RankTier)}
                    {filter_select(
                        env,
                        "match-filter-coinplay",
                        "matches.filter.coinPlay",
                        QField::CoinPlay,
                    )}
                    {filter_select(
                        env,
                        "match-filter-duration",
                        "matches.filter.duration",
                        QField::Duration,
                    )}
                    {text_filter(
                        env,
                        "match-filter-opp",
                        "matches.filter.oppName",
                        "matches.filter.oppNamePh",
                        QField::OppName,
                    )}
                    {text_filter(
                        env,
                        "match-filter-note",
                        "matches.filter.note",
                        "matches.filter.notePh",
                        QField::Note,
                    )}
                    {archived_toggle(env)}
                </div>
            </div>
            <p class="hint" data-i18n="matches.exportScope">{tr.t("matches.exportScope")}</p>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use hm_contract::types::MatchSummaryFacets;

    use super::*;
    use crate::i18n::I18n;

    fn tr() -> Tr {
        let tr = Tr::default();
        let mut dict = HashMap::new();
        dict.insert("matches.filter.all".to_owned(), "全部".to_owned());
        dict.insert("gt.GT_RANKED".to_owned(), "天梯".to_owned());
        tr.set(I18n::new("zh-CN".to_owned(), dict));
        tr
    }

    /// NEW-hmui-b2-05：没提交的文本筛选随下拉变更一起并进 `query`（去首尾空白），其余字段不动；再并一次没变化。
    #[test]
    fn pending_text_is_merged_into_the_query() {
        sto(|s| {
            s.query.set(MatchQuery {
                game_type: "GT_RANKED".into(),
                ..MatchQuery::default()
            });
            s.opp_text.set("  Bob ".into());
            s.note_text.set("tempo".into());
        });
        assert!(sync_text_query(), "文字并进去了");
        let q = sto(|s| s.query.get_untracked());
        assert_eq!(q.game_type, "GT_RANKED", "下拉的值保留");
        assert_eq!(q.opp_name, "Bob", "去首尾空白");
        assert_eq!(q.note, "tempo");
        assert!(!sync_text_query(), "没变化不再通知");
    }

    #[test]
    fn static_options_follow_ts_order() {
        let tr = tr();
        let values: Vec<String> = static_opts(tr, QField::Result)
            .into_iter()
            .map(|(v, _)| v)
            .collect();
        assert_eq!(values, vec!["", "WON", "LOST", "TIED"]);
        assert_eq!(static_opts(tr, QField::Duration).len(), 4);
        assert_eq!(static_opts(tr, QField::CoinPlay)[0].1, "全部");
        assert_eq!(
            static_opts(tr, QField::RankTier)
                .iter()
                .map(|(v, _)| v.as_str())
                .collect::<Vec<_>>(),
            ["", "bronze", "silver", "gold", "platinum", "diamond", "legend", "unknown"]
        );
    }

    #[test]
    fn facet_options_read_host_filter_options_and_keep_selection() {
        let tr = tr();
        sto(|s| {
            s.facets.set(Some(Arc::new(MatchSummaryFacets {
                game_types: vec!["GT_RANKED".into()],
                ..MatchSummaryFacets::default()
            })))
        });
        let opts = facet_opts(tr, QField::GameType, "GT_CASUAL");
        assert_eq!(opts[0], (String::new(), "全部".to_owned()));
        assert_eq!(
            opts[1],
            ("GT_CASUAL".to_owned(), "GT_CASUAL".to_owned()),
            "缺译回原文"
        );
        assert_eq!(opts[2], ("GT_RANKED".to_owned(), "天梯".to_owned()));
        let months = facet_opts(tr, QField::Month, "");
        assert_eq!(months.len(), 1, "没有月份时只剩「全部」");
    }
}
