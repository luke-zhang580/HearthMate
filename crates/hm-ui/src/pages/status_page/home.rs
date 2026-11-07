//! 首页的卡片：当前卡组、上一局、快捷操作，以及页头日期与「系统状态」抬头。
//! 今日战绩是本页的会话指标条（宿主判定），今日会话回顾沿用战绩页的组件；健康明细仍是本页的状态行，
//! 正常时收在「系统状态」下面。
//!
//! 数据只读现有的帧与命令：卡组读帧里的 `deck` / `game`，对局读 `get-match-page` 不带筛选的第一页。

use std::time::Duration;

use hm_contract::ipc::MatchPageRow;
use hm_contract::types::{DeckSource, StatusHealthKind, WrTone};
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};

use super::actions::{export_diagnostics, open_logs, refresh_cards, write_setting, Env};
use crate::app::{activate, AppCtx, MainCard, MainState, Tab};
use crate::bridge;
use crate::feedback::{toast, ToastKind};
use crate::i18n::Tr;
use crate::pages::matches::{latest_rows, match_cells, open_match};
use crate::pages::{
    chip, display_deck_name, fmt_time, go_settings, icon, js_num, js_options, klass_tile,
    mini_curve, t_enum,
};

/// 对局读取失败后的重试间隔。
const RETRY_MS: u64 = 10_000;
/// 快捷操作里「导出诊断包」的 id（「关于」的「反馈」深链目标）。
pub(super) const EXPORT_DIAGNOSTICS_ID: &str = "home-export-diagnostics";

/// 页头日期：月日 + 星期，随界面语言。
pub(super) fn today_text(lang: &str) -> String {
    let opts = js_options(&[("month", "long"), ("day", "numeric"), ("weekday", "short")]);
    String::from(js_sys::Date::new_0().to_locale_date_string(lang, &opts))
}

/// 悬浮层是否锁定（设置表里的 `clickThroughLocked`；首帧前按未锁定）。
pub(super) fn overlay_locked(s: &MainState) -> bool {
    s.settings_json
        .get("clickThroughLocked")
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// 翻转悬浮层锁定；写失败由 [`write_setting`] 报 toast。
pub(super) fn toggle_lock(tr: Tr, locked: bool) {
    spawn_local(async move {
        let _saved = write_setting(tr, json!({ "clickThroughLocked": !locked })).await;
    });
}

/// 卡片抬头：标题 + 右侧跳到 `tab`。
fn card_head(ctx: AppCtx, title: &'static str, link: &'static str, tab: Tab) -> impl IntoView {
    let tr = ctx.tr;
    view! {
        <div class="home-head">
            <h2 data-i18n=title>{tr.t(title)}</h2>
            <button type="button" class="btn ghost sm" on:click=move |_| activate(ctx, tab)>
                <span data-i18n=link>{tr.t(link)}</span>
                {icon("i-chevron-right", "ic sm")}
            </button>
        </div>
    }
}

/* ───────────────────────── 当前卡组 ───────────────────────── */

/// 「当前卡组」读的帧切片（按值比较：热帧里别的字段变了不重排本卡）。
#[derive(Clone, Debug, PartialEq)]
struct DeckSlice {
    name: String,
    klass: Option<String>,
    format: Option<String>,
    source: DeckSource,
    code: Option<String>,
    /// 本机同牌表战绩：（胜-负，胜率，形状类）
    record: Option<(String, String, &'static str)>,
    curve: [i64; 8],
}

/// 0–6 费与 7+ 的初始张数。
fn curve_buckets(cards: &[MainCard]) -> [i64; 8] {
    let mut buckets = [0; 8];
    for c in cards {
        buckets[c.cost.clamp(0, 7) as usize] += c.initial.max(0);
    }
    buckets
}

fn deck_slice(tr: Tr, s: &MainState) -> Option<DeckSlice> {
    let d = s.deck.as_ref()?;
    let g = &s.game;
    let record = d.record.as_ref().map(|r| {
        let (w, l, rate) = (r.w.to_string(), r.l.to_string(), js_num(r.rate));
        (
            tr.fmt("arena.record", &[("w", w.as_str()), ("l", l.as_str())]),
            tr.fmt("cloud.wr", &[("n", rate.as_str())]),
            r.rate_tone.map_or("neutral", WrTone::shape_class),
        )
    });
    Some(DeckSlice {
        name: display_deck_name(
            tr,
            &d.name,
            g.game_type.as_deref(),
            g.is_arena.unwrap_or(false),
        ),
        klass: g.my_class.clone().filter(|k| !k.is_empty()),
        format: g.format_type.clone().filter(|f| !f.is_empty()),
        source: d.source,
        code: d.code.clone().filter(|c| !c.is_empty()),
        record,
        curve: curve_buckets(&d.cards),
    })
}

/// 「复制卡组码」：复制失败是剪贴板的事，不报保存失败。
async fn copy_code(tr: Tr, code: String) {
    if bridge::write_clipboard(&code).await {
        toast(ToastKind::Ok, tr.get("toast.copied"));
    } else {
        toast(ToastKind::Err, tr.get("decklib.err.copy"));
    }
}

fn deck_body(tr: Tr, d: DeckSlice) -> impl IntoView {
    let mut chips = Vec::new();
    if let Some(k) = d.klass.as_deref() {
        let text = t_enum(tr, "class", Some(k));
        chips
            .push(view! { <span class="chip">{klass_tile(Some(k), "sm")}{text}</span> }.into_any());
    }
    if let Some(f) = d.format.as_deref() {
        chips.push(chip(t_enum(tr, "ft", Some(f)), "").into_any());
    }
    let source = match d.source {
        DeckSource::Auto => Some("deck.source.auto"),
        DeckSource::Manual => Some("deck.source.manual"),
        DeckSource::None => None,
    };
    if let Some(key) = source {
        chips.push(chip(tr.get(key), "").into_any());
    }
    let record = d.record.map(|(wl, rate, shape)| {
        view! {
            <span class="pill">
                {wl}
                <span class=format!("shape {shape}")>{rate}</span>
            </span>
        }
    });
    let copyable = d.code.is_some();
    let code = d.code;
    let on_copy = move |_| {
        if let Some(code) = code.clone() {
            spawn_local(copy_code(tr, code));
        }
    };
    let name = d.name;
    let title = name.clone();
    view! {
        <div class="home-deck-name" title=title>{name}</div>
        <div class="home-chips">{chips}</div>
        <div class="home-deck-row">{record}{mini_curve(&d.curve)}</div>
        <div class="btn-row">
            <button type="button" class="btn" disabled=!copyable on:click=on_copy>
                {icon("i-copy", "ic")}
                <span data-i18n="decklib.copy">{tr.t("decklib.copy")}</span>
            </button>
        </div>
    }
}

/// 「当前卡组」卡：没有卡组时说明怎么来（首帧前留空）。
pub(super) fn deck_card(ctx: AppCtx) -> impl IntoView {
    let tr = ctx.tr;
    let deck = Memo::new(move |_| {
        ctx.state
            .with(|s| s.as_deref().and_then(|s| deck_slice(tr, s)))
    });
    let ready = Memo::new(move |_| ctx.state.with(Option::is_some));
    let body = move || {
        match deck.get() {
        Some(d) => deck_body(tr, d).into_any(),
        None => ready
            .get()
            .then(|| {
                view! {
                    <div class="home-empty">
                        <b data-i18n="deck.empty.title">{tr.t("deck.empty.title")}</b>
                        <span class="hint" data-i18n="deck.empty.desc">{tr.t("deck.empty.desc")}</span>
                    </div>
                }
            })
            .into_any(),
    }
    };
    view! {
        <section class="card col-7 home-card" id="home-deck">
            {card_head(ctx, "home.deck", "home.viewDeck", Tab::Deck)}
            {body}
        </section>
    }
}

/* ───────────────────────── 上一局 ───────────────────────── */

/// 最新一局的读取状态。
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Recent {
    Loading,
    /// 没有对局时为空
    Ready(Vec<MatchPageRow>),
    /// 读取失败且手上没有旧结果（有旧结果时继续显示旧的）
    Failed,
}

/// 最新一局（不带筛选）：战绩变了或主播模式切换时重拉，乱序旧回包丢弃；失败按固定间隔重试。
/// 切入主播模式时先清空：脱敏回包到达前不留真实对手名。
pub(super) fn last_match(ctx: AppCtx) -> RwSignal<Recent> {
    let rows = RwSignal::new(Recent::Loading);
    let seq = RwSignal::new(0_u64);
    let retry = RwSignal::new(0_u32);
    let key = Memo::new(move |_| {
        ctx.state.with(|s| {
            s.as_deref()
                .map(|s| (s.matches_revision, s.settings.streamer_mode))
        })
    });
    Effect::new(move |prev: Option<Option<(i64, bool)>>| {
        let now = key.get();
        let Some((_, streamer)) = now else {
            return now;
        };
        if streamer && prev.flatten().is_some_and(|(_, was)| !was) {
            rows.set(Recent::Loading);
        }
        retry.track();
        let mine = seq.get_untracked() + 1;
        seq.set(mine);
        spawn_local(async move {
            let res = latest_rows(1).await;
            if seq.try_get_untracked() != Some(mine) {
                return;
            }
            match res {
                Ok(list) => rows.set(Recent::Ready(list)),
                Err(err) => {
                    bridge::report_error("get-match-page", &err);
                    if !matches!(rows.get_untracked(), Recent::Ready(_)) {
                        rows.set(Recent::Failed);
                    }
                    set_timeout(
                        move || {
                            let _alive = retry.try_update(|n| *n += 1);
                        },
                        Duration::from_millis(RETRY_MS),
                    );
                }
            }
        });
        now
    });
    rows
}

/// 没有对局 / 读取失败时的说明（读取中留空）。
fn recent_note(tr: Tr, state: &Recent) -> Option<AnyView> {
    let (title, desc) = match state {
        Recent::Ready(rows) if rows.is_empty() => ("matches.empty.none", "matches.empty.noneDesc"),
        Recent::Failed => ("matches.empty.loadFailed", "matches.empty.loadFailedDesc"),
        _ => return None,
    };
    Some(
        view! {
            <div class="home-empty">
                <b data-i18n=title>{tr.t(title)}</b>
                <span class="hint" data-i18n=desc>{tr.t(desc)}</span>
            </div>
        }
        .into_any(),
    )
}

/// 一方：职业色块 + 名字（战棋没有职业，只写英雄名 / 大厅）。
fn side_view(klass: Option<String>, text: String) -> impl IntoView {
    view! {
        <span class="home-side">
            {klass.map(|k| klass_tile(Some(k.as_str()), "sm"))}
            <span>{text}</span>
        </span>
    }
}

fn last_body(ctx: AppCtx, lang: &str, m: &MatchPageRow) -> impl IntoView {
    let tr = ctx.tr;
    let c = match_cells(tr, m);
    let turns = (m.turns > 0).then(|| tr.fmt_plural("home.turns", m.turns, &[]));
    let meta = [
        Some(fmt_time(lang, m.ts)),
        Some(c.mode),
        turns,
        Some(c.duration),
    ]
    .into_iter()
    .flatten()
    .filter(|s| !s.is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let key = m.record_key.clone();
    view! {
        <div class="home-last">
            <span class=format!("home-res {}", c.result_class)>{c.result_text}</span>
            <div class="home-last-main">
                <div class="home-vs">
                    {side_view(c.mine_class, c.mine)}
                    <span class="hint" data-i18n="home.vs">{tr.t("home.vs")}</span>
                    {side_view(c.opp_class, c.opp)}
                </div>
                <div class="hint">{meta}</div>
            </div>
            <button type="button" class="btn" on:click=move |_| open_match(ctx, key.clone())>
                {icon("i-play", "ic")}
                <span data-i18n="home.replay">{tr.t("home.replay")}</span>
            </button>
        </div>
    }
}

/// 「上一局」卡。
pub(super) fn last_card(ctx: AppCtx, rows: RwSignal<Recent>, lang: Memo<String>) -> impl IntoView {
    let tr = ctx.tr;
    let body = move || {
        let lang = lang.get();
        rows.with(|r| match r {
            Recent::Ready(list) if !list.is_empty() => {
                Some(last_body(ctx, &lang, &list[0]).into_any())
            }
            other => recent_note(tr, other),
        })
    };
    view! {
        <section class="card col-7 home-card" id="home-last">
            {card_head(ctx, "home.last", "home.allMatches", Tab::Matches)}
            {body}
        </section>
    }
}

/* ───────────────────────── 快捷操作 ───────────────────────── */

/// 快捷操作的一颗。
#[derive(Clone, Copy)]
enum Quick {
    Refresh,
    Logs,
    Diag,
    OverlaySettings,
}

fn action(env: Env, logs_busy: RwSignal<bool>, which: Quick) -> impl IntoView {
    let tr = env.ctx.tr;
    let (id, href, key, busy) = match which {
        Quick::Refresh => (
            None,
            "#i-refresh",
            "btn.refreshCards",
            Some(env.refresh_busy),
        ),
        Quick::Logs => (None, "#i-folder", "btn.openLogs", Some(logs_busy)),
        // 「关于」的「反馈」深链到这里：结论条只在异常时出现，这颗在首页常驻
        Quick::Diag => (
            Some(EXPORT_DIAGNOSTICS_ID),
            "#i-download",
            "btn.exportDiagnostics",
            Some(env.diag_busy),
        ),
        Quick::OverlaySettings => (None, "#i-settings", "home.overlaySettings", None),
    };
    let busy = move || busy.is_some_and(|b| b.get());
    let run = move |_| match which {
        Quick::Refresh => refresh_cards(env),
        Quick::Logs => open_logs(tr, logs_busy),
        Quick::Diag => export_diagnostics(env),
        Quick::OverlaySettings => go_settings(env.ctx, "set-overlay"),
    };
    view! {
        <button
            type="button"
            id=id
            class="btn"
            class:is-loading=busy
            disabled=busy
            on:click=run
        >
            <svg class="ic" aria-hidden="true">
                <use href=href></use>
            </svg>
            <span data-i18n=key>{tr.t(key)}</span>
        </button>
    }
}

/// 「快捷操作」卡：刷新卡牌、日志目录、诊断包、悬浮层设置（预览在页头，预览 / 锁定也在侧栏小卡）。
pub(super) fn actions_card(env: Env) -> impl IntoView {
    let tr = env.ctx.tr;
    let logs_busy = RwSignal::new(false);
    let buttons = [
        Quick::Refresh,
        Quick::Logs,
        Quick::Diag,
        Quick::OverlaySettings,
    ]
    .into_iter()
    .map(|which| action(env, logs_busy, which))
    .collect_view();
    view! {
        <section class="card col-5 home-card" id="home-actions">
            <div class="home-head">
                <h2 data-i18n="home.actions">{tr.t("home.actions")}</h2>
            </div>
            <div class="home-actions">{buttons}</div>
        </section>
    }
}

/* ───────────────────────── 系统状态 ───────────────────────── */

/// 「系统状态」展开状态：异常时自动展开、恢复正常时自动收起，其间按用户的点击。
pub(super) fn system_open(kind: Memo<Option<StatusHealthKind>>) -> RwSignal<bool> {
    let open = RwSignal::new(false);
    Effect::new(move |_| {
        if let Some(kind) = kind.get() {
            open.set(kind != StatusHealthKind::Ok);
        }
    });
    open
}

/// 「系统状态」抬头：点了展开 / 收起下面的状态行；右侧是健康汇总（与侧栏胶囊同一句）。
pub(super) fn system_head(
    tr: Tr,
    open: RwSignal<bool>,
    kind: Memo<Option<StatusHealthKind>>,
    summary: Memo<String>,
) -> impl IntoView {
    let chip_class = move || match kind.get() {
        Some(StatusHealthKind::Warn) => "chip warn",
        Some(StatusHealthKind::Err) => "chip err",
        Some(StatusHealthKind::Ok) => "chip ok",
        None => "chip hidden",
    };
    view! {
        <button
            type="button"
            class="card col-12 home-sys"
            id="home-sys"
            aria-expanded=move || if open.get() { "true" } else { "false" }
            on:click=move |_| open.update(|o| *o = !*o)
        >
            {icon("i-chevron-right", "ic sm chev")}
            <span class="t" data-i18n="home.system">{tr.t("home.system")}</span>
            <span class=chip_class>{move || summary.get()}</span>
        </button>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(cost: i64, initial: i64) -> MainCard {
        MainCard {
            cost,
            initial,
            ..MainCard::default()
        }
    }

    #[test]
    fn curve_counts_initial_copies_with_seven_plus_bucket() {
        let cards = [card(0, 1), card(2, 2), card(7, 1), card(10, 2), card(-1, 1)];
        assert_eq!(curve_buckets(&cards), [2, 0, 2, 0, 0, 0, 0, 3]);
    }

    #[test]
    fn lock_state_reads_the_settings_map() {
        let mut s = MainState::default();
        assert!(!overlay_locked(&s), "首帧前按未锁定");
        let mut map = serde_json::Map::new();
        map.insert("clickThroughLocked".into(), json!(true));
        s.settings_json = std::sync::Arc::new(map);
        assert!(overlay_locked(&s));
    }
}
