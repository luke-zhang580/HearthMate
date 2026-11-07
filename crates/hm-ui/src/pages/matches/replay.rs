//! 明细行的时间轴与逐步回放（对照 `appMatches/replay.ts`；游标 / 方向键目标口径照 `src/shared/matches.ts`
//! 的 `playsThroughStep` / `countPlaysByCard` / `replayArrowTarget` / `dropReplayCursor`）。
//!
//! 游标按战绩键存在页内状态（`steps`，保插入序）：进入逐步回放时整条时间轴换结构（多出步进条与「至此打出」），
//! 单步只改高亮 / 控件 / 累计出牌（细粒度信号，TS 的 `applyMatchReplayDom`）。自动播放 900 ms 一步，走到
//! 最后一步、行被折叠或离开本页即停。方向键只驱动仍展开的步进行（R-09），焦点在输入控件里不接管。

use std::cell::RefCell;
use std::collections::HashSet;
use std::time::Duration;

use hm_contract::types::{MatchPlayedCard, MatchSide, MatchTimelinePlay};
use leptos::prelude::*;
use wasm_bindgen::JsCast;

use super::store::{book, sto, Detail, DetailRow};
use crate::i18n::Tr;
use crate::pages::{attr_selector, icon};

/// 自动播放间隔。
const PLAY_INTERVAL_MS: u64 = 900;

thread_local! {
    static PLAY_TIMER: RefCell<Option<crate::timers::Timer>> = const { RefCell::new(None) };
}

/* ───────────────────────── 纯函数：游标 ───────────────────────── */

/// 某行的游标（`st.matchReplayStep.get(key)`）。
pub(super) fn step_in(steps: &[(String, i64)], key: &str) -> Option<i64> {
    steps.iter().find(|(k, _)| k == key).map(|(_, step)| *step)
}

/// 夹进 `0..len`（`Math.max(0, Math.min(len - 1, step))`）。
fn clamp_step(step: i64, len: usize) -> i64 {
    step.clamp(0, (len as i64 - 1).max(0))
}

/// 单步写游标的目标（`setMatchReplayStep`）：空时间轴不写（`None`），否则夹进 `0..len`。
fn step_target(raw: i64, len: usize) -> Option<i64> {
    (len > 0).then(|| clamp_step(raw, len))
}

/// 「上一步」不可用：已在第一步（TS `prev.disabled = step <= 0`）。
fn prev_disabled(cur: i64) -> bool {
    cur <= 0
}

/// 「下一步」不可用：已在最后一步（TS `next.disabled = step >= events.length - 1`；空时间轴同样不可用）。
fn next_disabled(cur: i64, len: usize) -> bool {
    cur >= len as i64 - 1
}

/// 自动播放的下一拍（`tickMatchReplayPlay`）：行已折叠、时间轴为空或已到最后一步 → `None`（停）；否则走一步。
fn tick_step(open: bool, len: usize, cur: i64) -> Option<i64> {
    (open && len > 0 && !next_disabled(cur, len)).then_some(cur + 1)
}

/// 写游标：已有键原位改（`Map.set` 保序），新键追加到末尾。
fn put_step(steps: &mut Vec<(String, i64)>, key: &str, step: i64) {
    match steps.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = step,
        None => steps.push((key.to_owned(), step)),
    }
}

/// 折叠一行时删掉它的游标（`dropReplayCursor`，R-10）。
pub(super) fn drop_step(steps: &mut Vec<(String, i64)>, key: &str) {
    steps.retain(|(k, _)| k != key);
}

/// 方向键的目标行（`replayArrowTarget`）：优先当前焦点；否则最近一个仍展开且在步进态的行。
fn arrow_target(
    focus: &str,
    steps: &[(String, i64)],
    expanded: &HashSet<String>,
) -> Option<String> {
    if !focus.is_empty() && steps.iter().any(|(k, _)| k == focus) && expanded.contains(focus) {
        return Some(focus.to_owned());
    }
    steps
        .iter()
        .rev()
        .find(|(k, _)| expanded.contains(k))
        .map(|(k, _)| k.clone())
}

/// 截至第 `step` 步某一方打出的牌，按卡聚合计数（`countPlaysByCard(playsThroughStep(...))`，首见序）。
fn plays_through(events: &[MatchTimelinePlay], step: i64, side: MatchSide) -> Vec<MatchPlayedCard> {
    let end = if step < 0 {
        events.len()
    } else {
        usize::try_from(step + 1).map_or(events.len(), |n| n.min(events.len()))
    };
    let mut out: Vec<MatchPlayedCard> = Vec::new();
    for ev in events[..end].iter().filter(|e| e.side == side) {
        match out.iter_mut().find(|c| c.card_id == ev.card_id) {
            Some(card) => card.count += 1,
            None => out.push(MatchPlayedCard {
                card_id: ev.card_id.clone(),
                name: ev.name.clone(),
                count: 1,
            }),
        }
    }
    out
}

fn events_of(row: &DetailRow) -> &[MatchTimelinePlay] {
    row.timeline.as_deref().unwrap_or_default()
}

/* ───────────────────────── 游标 / 播放的副作用 ───────────────────────── */

/// 某行时间轴的长度（方向键用；找不到行 / 旧记录为 `None`）。
fn events_len(key: &str) -> Option<usize> {
    sto(|s| {
        s.details.with_untracked(|details| match details.get(key) {
            Some(Detail::Ready(row)) => row.timeline.as_ref().map(Vec::len),
            _ => None,
        })
    })
}

/// `setMatchReplayStep`：夹住后写游标并把方向键焦点给这一行。
fn set_step(key: &str, raw: i64, len: usize) {
    let Some(step) = step_target(raw, len) else {
        return;
    };
    sto(|s| s.steps.update(|v| put_step(v, key, step)));
    book(|b| b.replay_focus = key.to_owned());
}

/// 进入 / 退出逐步回放（`toggleMatchReplay`）。
fn toggle_replay(key: &str) {
    let stepping = sto(|s| s.steps.with_untracked(|v| step_in(v, key).is_some()));
    if stepping {
        stop_play();
        sto(|s| s.steps.update(|v| drop_step(v, key)));
        book(|b| {
            if b.replay_focus == key {
                b.replay_focus.clear();
            }
        });
    } else {
        sto(|s| s.steps.update(|v| put_step(v, key, 0)));
        book(|b| b.replay_focus = key.to_owned());
    }
}

/// 停掉自动播放（`stopMatchReplayPlay`）。
pub(super) fn stop_play() {
    PLAY_TIMER.with_borrow_mut(|slot| {
        if let Some(handle) = slot.take() {
            handle.clear();
        }
    });
    sto(|s| {
        if s.playing.with_untracked(Option::is_some) {
            s.playing.set(None);
        }
    });
}

fn tick(key: &str, len: usize) {
    let open = sto(|s| s.expanded.with_untracked(|e| e.contains(key)));
    let cur = sto(|s| s.steps.with_untracked(|v| step_in(v, key))).unwrap_or(0);
    match tick_step(open, len, cur) {
        Some(next) => sto(|s| s.steps.update(|v| put_step(v, key, next))),
        None => stop_play(),
    }
}

/// `startMatchReplayPlay`：先停掉别的行，再每 900 ms 走一步。
fn start_play(key: String, len: usize) {
    stop_play();
    sto(|s| s.playing.set(Some(key.clone())));
    let handle = crate::timers::interval(
        move || tick(&key, len),
        Duration::from_millis(PLAY_INTERVAL_MS),
    );
    if let Some(handle) = handle {
        PLAY_TIMER.with_borrow_mut(|slot| *slot = Some(handle));
    }
}

/// 方向键单步（只在本页挂载期间监听；焦点在输入控件里不接管，未命中不 `preventDefault`）。
fn on_arrow_key(ev: web_sys::KeyboardEvent) {
    let delta = match ev.key().as_str() {
        "ArrowLeft" => -1,
        "ArrowRight" => 1,
        _ => return,
    };
    if let Some(target) = ev.target() {
        if target.dyn_ref::<web_sys::HtmlInputElement>().is_some()
            || target.dyn_ref::<web_sys::HtmlTextAreaElement>().is_some()
            || target.dyn_ref::<web_sys::HtmlSelectElement>().is_some()
        {
            return;
        }
    }
    let focus = book(|b| b.replay_focus.clone());
    let target = sto(|s| {
        s.steps
            .with_untracked(|v| s.expanded.with_untracked(|e| arrow_target(&focus, v, e)))
    });
    let Some(key) = target else {
        return;
    };
    let Some(len) = events_len(&key) else {
        return;
    };
    let cur = sto(|s| s.steps.with_untracked(|v| step_in(v, &key))).unwrap_or(0);
    set_step(&key, cur + delta, len);
    ev.prevent_default();
}

/// 页面挂载时装上方向键监听；离开本页时摘掉监听并停掉自动播放（TS 切页签即停）。
pub(super) fn install() {
    let keys = window_event_listener(leptos::ev::keydown, on_arrow_key);
    on_cleanup(move || {
        keys.remove();
        stop_play();
    });
}

/// 只滚时间轴列表、不带动 `#content`（`scrollReplayCurrentIntoView`）。
fn scroll_current_into_view(key: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let selector = format!(
        "tr.match-detail-row{} .match-timeline-list",
        attr_selector("data-match-key", key)
    );
    let Some(list) = doc.query_selector(&selector).ok().flatten() else {
        return;
    };
    let Some(play) = list
        .query_selector(".match-timeline-play.current")
        .ok()
        .flatten()
    else {
        return;
    };
    let scroll = f64::from(list.scroll_top());
    let rel_top =
        play.get_bounding_client_rect().top() - list.get_bounding_client_rect().top() + scroll;
    let height = play
        .dyn_ref::<web_sys::HtmlElement>()
        .map_or(0, web_sys::HtmlElement::offset_height);
    let rel_bottom = rel_top + f64::from(height);
    let client = f64::from(list.client_height());
    if rel_top < scroll {
        list.set_scroll_top(rel_top as i32);
    } else if rel_bottom > scroll + client {
        list.set_scroll_top((rel_bottom - client) as i32);
    }
}

/* ───────────────────────── 视图 ───────────────────────── */

/// 出牌列表（`renderPlayedList`）；旧记录无数据时占位。
pub(super) fn played_list(tr: Tr, cards: &[MatchPlayedCard]) -> AnyView {
    if cards.is_empty() {
        return view! { <p class="hint">{tr.get("matches.noDetail")}</p> }.into_any();
    }
    let items = cards
        .iter()
        .map(|c| {
            let tip = c.name.clone();
            let text = format!("{} ×{}", c.name, c.count);
            view! { <li data-tip=tip.clone() title=tip>{text}</li> }
        })
        .map(IntoAny::into_any)
        .collect_view();
    view! { <ul class="match-played-list">{items}</ul> }.into_any()
}

/// 「至此打出」（`fillReplayThrough`）。
fn through_view(tr: Tr, events: &[MatchTimelinePlay], step: i64) -> impl IntoView {
    let blocks = [
        (MatchSide::Me, "matches.replayMine"),
        (MatchSide::Opp, "matches.replayOpp"),
    ]
    .into_iter()
    .filter_map(|(side, label)| {
        let cards = plays_through(events, step, side);
        (!cards.is_empty()).then(|| {
            view! {
                <div class="hint">{tr.get(label)}</div>
                {played_list(tr, &cards)}
            }
        })
    })
    .map(IntoAny::into_any)
    .collect_view();
    view! {
        <div class="match-replay-through">
            <div class="hint">{tr.get("matches.replayThrough")}</div>
            {blocks}
        </div>
    }
}

/// 步进态的控件：上一步 / 下一步 / 位置 / 跳到回合 / 播放（`renderMatchTimeline` 的 stepping 分支）。
fn step_controls(tr: Tr, row: &DetailRow, key: &str, step: Memo<Option<i64>>) -> impl IntoView {
    let events = events_of(row);
    let len = events.len();
    let len_text = len.to_string();
    let cur = move || step.get().unwrap_or(0);
    let (k_prev, k_next, k_jump, k_play) = (
        key.to_owned(),
        key.to_owned(),
        key.to_owned(),
        key.to_owned(),
    );
    let k_playing = key.to_owned();
    let playing =
        Memo::new(move |_| sto(|s| s.playing.with(|p| p.as_deref() == Some(k_playing.as_str()))));
    let pos = move || {
        let n = (cur() + 1).to_string();
        tr.fmt(
            "matches.replayStep",
            &[("n", n.as_str()), ("total", len_text.as_str())],
        )
    };
    let mut turns: Vec<i64> = Vec::new();
    for ev in events {
        if !turns.contains(&ev.turn) {
            turns.push(ev.turn);
        }
    }
    let jump = (turns.len() > 1).then(|| {
        let initial = step
            .get_untracked()
            .and_then(|s| usize::try_from(s).ok())
            .and_then(|s| events.get(s))
            .map(|e| e.turn);
        let options = turns
            .iter()
            .map(|turn| {
                let value = turn.to_string();
                let label = tr.fmt("matches.timelineTurn", &[("n", value.as_str())]);
                let picked = Some(*turn) == initial;
                view! { <option value=value selected=picked>{label}</option> }
            })
            .map(IntoAny::into_any)
            .collect_view();
        let row_for_value = row.clone();
        let current_turn = move || {
            step.get()
                .and_then(|s| usize::try_from(s).ok())
                .and_then(|s| events_of(&row_for_value).get(s).map(|e| e.turn.to_string()))
                .unwrap_or_default()
        };
        let row_for_jump = row.clone();
        let on_jump = move |ev: web_sys::Event| {
            let want = event_target::<web_sys::HtmlSelectElement>(&ev)
                .value()
                .parse::<i64>()
                .ok();
            let idx = events_of(&row_for_jump)
                .iter()
                .position(|e| Some(e.turn) == want);
            if let Some(idx) = idx {
                set_step(&k_jump, idx as i64, len);
            }
        };
        view! {
            <select
                data-replay="jump"
                aria-label=tr.get("matches.replayTurn")
                prop:value=current_turn
                on:change=on_jump
            >
                {options}
            </select>
        }
    });
    let on_play = move |_| {
        if playing.get_untracked() {
            stop_play();
        } else {
            start_play(k_play.clone(), len);
        }
    };
    view! {
        <button
            type="button"
            class="btn secondary"
            data-replay="prev"
            disabled=move || prev_disabled(cur())
            on:click=move |_| set_step(&k_prev, step.get_untracked().unwrap_or(0) - 1, len)
        >
            {icon("i-chevron-left", "ic")}
            <span>{tr.get("matches.replayPrev")}</span>
        </button>
        <button
            type="button"
            class="btn secondary"
            data-replay="next"
            disabled=move || next_disabled(cur(), len)
            on:click=move |_| set_step(&k_next, step.get_untracked().unwrap_or(0) + 1, len)
        >
            {icon("i-chevron-right", "ic")}
            <span>{tr.get("matches.replayNext")}</span>
        </button>
        <span class="hint" data-replay="pos">{pos}</span>
        {jump}
        <button
            type="button"
            class="btn secondary"
            data-replay="play"
            aria-pressed=move || if playing.get() { "true" } else { "false" }
            on:click=on_play
        >
            {icon("i-timer", "ic")}
            <span>
                {move || {
                    tr.get(if playing.get() { "matches.replayPause" } else { "matches.replayPlay" })
                }}
            </span>
        </button>
    }
}

/// 逐条打出的列表：回合标题可点 / 回车跳到该回合第一步；步进态下之后的步 `dim`、当前步 `current`。
fn timeline_list(tr: Tr, row: &DetailRow, key: &str, step: Memo<Option<i64>>) -> impl IntoView {
    let events = events_of(row);
    let len = events.len();
    let mut items: Vec<AnyView> = Vec::with_capacity(len + 8);
    let mut last_turn = None;
    for (i, ev) in events.iter().enumerate() {
        let i = i as i64;
        if last_turn != Some(ev.turn) {
            last_turn = Some(ev.turn);
            let n = ev.turn.to_string();
            let label = tr.fmt("matches.timelineTurn", &[("n", n.as_str())]);
            let (k_click, k_key) = (key.to_owned(), key.to_owned());
            let on_key = move |e: web_sys::KeyboardEvent| {
                let k = e.key();
                if k == "Enter" || k == " " {
                    e.prevent_default();
                    set_step(&k_key, i, len);
                }
            };
            items.push(
                view! {
                    <div
                        class="match-timeline-turn"
                        tabindex="0"
                        on:click=move |_| set_step(&k_click, i, len)
                        on:keydown=on_key
                    >
                        {label}
                    </div>
                }
                .into_any(),
            );
        }
        let side = if ev.side == MatchSide::Me {
            "me"
        } else {
            "opp"
        };
        let side_text = tr.get(if ev.side == MatchSide::Me {
            "matches.timelineMe"
        } else {
            "matches.timelineOpp"
        });
        let class = move || {
            let mut class = format!("match-timeline-play {side}");
            match step.get() {
                Some(s) if i > s => class.push_str(" dim"),
                Some(s) if i == s => class.push_str(" current"),
                _ => {}
            }
            class
        };
        items.push(
            view! {
                <div class=class data-card-id=ev.card_id.clone()>
                    <span class="side">{side_text}</span>
                    <span class="name">{ev.name.clone()}</span>
                </div>
            }
            .into_any(),
        );
    }
    view! { <div class="match-timeline-list">{items}</div> }
}

/// 明细行的时间轴（`renderMatchTimeline`）：旧记录没有采集时不占行；采集了但无打出写一行说明。
pub(super) fn timeline(tr: Tr, row: &DetailRow, key: &str) -> Option<AnyView> {
    let len = row.timeline.as_ref()?.len();
    let title = tr.get("matches.timeline");
    if len == 0 {
        return Some(
            view! {
                <div class="match-timeline">
                    <h3>{title}</h3>
                    <div class="hint">{tr.get("matches.timelineEmpty")}</div>
                </div>
            }
            .into_any(),
        );
    }
    let k_step = key.to_owned();
    let step = Memo::new(move |_| {
        sto(|s| s.steps.with(|v| step_in(v, &k_step))).map(|st| clamp_step(st, len))
    });
    let stepping = Memo::new(move |_| step.get().is_some());

    // 进入 / 退出步进：换步进条的结构（按钮文案 + 控件组）
    let (bar_row, bar_key) = (row.clone(), key.to_owned());
    let bar = move || {
        let on = stepping.get();
        let (row, key) = (bar_row.clone(), bar_key.clone());
        untrack(move || {
            let label = tr.get(if on {
                "matches.replayAll"
            } else {
                "matches.replay"
            });
            let controls = on.then(|| step_controls(tr, &row, &key, step));
            view! {
                <div class="match-replay-bar">
                    <button
                        type="button"
                        class="btn secondary"
                        on:click=move |_| toggle_replay(&key)
                    >
                        {icon("i-play", "ic")}
                        <span>{label}</span>
                    </button>
                    {controls}
                </div>
            }
        })
    };
    let through_row = row.clone();
    let through = move || {
        step.get()
            .map(|s| untrack(|| through_view(tr, events_of(&through_row), s)))
    };
    // 单步后把当前步滚进时间轴列表的可视区
    let scroll_key = key.to_owned();
    Effect::new(move |_| {
        if step.get().is_some() {
            let key = scroll_key.clone();
            request_animation_frame(move || scroll_current_into_view(&key));
        }
    });
    let list = timeline_list(tr, row, key, step);
    Some(
        view! {
            <div class="match-timeline">
                <h3>{title}</h3>
                {bar}
                {list}
                {through}
            </div>
        }
        .into_any(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(turn: i64, side: MatchSide, id: &str) -> MatchTimelinePlay {
        MatchTimelinePlay {
            turn,
            side,
            card_id: id.to_owned(),
            name: format!("n-{id}"),
        }
    }

    #[test]
    fn cursors_keep_insertion_order_and_clamp() {
        let mut steps = Vec::new();
        put_step(&mut steps, "a", 0);
        put_step(&mut steps, "b", 3);
        put_step(&mut steps, "a", 2);
        assert_eq!(
            steps,
            vec![("a".to_owned(), 2), ("b".to_owned(), 3)],
            "Map.set 保序"
        );
        assert_eq!(step_in(&steps, "b"), Some(3));
        drop_step(&mut steps, "a");
        assert_eq!(step_in(&steps, "a"), None);
        assert_eq!(clamp_step(-3, 5), 0);
        assert_eq!(clamp_step(9, 5), 4);
        assert_eq!(clamp_step(2, 0), 0);
    }

    #[test]
    fn arrow_target_prefers_focus_then_latest_expanded() {
        let steps = vec![
            ("a".to_owned(), 0),
            ("b".to_owned(), 1),
            ("c".to_owned(), 2),
        ];
        let expanded: HashSet<String> = ["a", "b"].iter().map(|s| (*s).to_owned()).collect();
        assert_eq!(arrow_target("a", &steps, &expanded).as_deref(), Some("a"));
        assert_eq!(
            arrow_target("c", &steps, &expanded).as_deref(),
            Some("b"),
            "焦点行已折叠：取最近一个仍展开的（R-09）"
        );
        assert_eq!(arrow_target("", &[], &expanded), None);
    }

    #[test]
    fn plays_through_counts_by_card_up_to_step() {
        let events = vec![
            play(1, MatchSide::Me, "A"),
            play(1, MatchSide::Opp, "X"),
            play(2, MatchSide::Me, "A"),
            play(2, MatchSide::Me, "B"),
        ];
        let mine = plays_through(&events, 2, MatchSide::Me);
        assert_eq!(mine.len(), 1);
        assert_eq!((mine[0].card_id.as_str(), mine[0].count), ("A", 2));
        let all = plays_through(&events, -1, MatchSide::Me);
        let ids: Vec<&str> = all.iter().map(|c| c.card_id.as_str()).collect();
        assert_eq!(ids, vec!["A", "B"], "首见序");
        assert_eq!(plays_through(&events, 0, MatchSide::Opp).len(), 0);
        assert_eq!(plays_through(&events, 99, MatchSide::Opp).len(), 1);
    }

    /// 上一步 / 下一步的可用边界（TS `replay.ts` 的 `prev.disabled = step <= 0` / `next.disabled = step >= len - 1`）：
    /// 94da61de 修过「下一步」恒可用（`view!` 属性里的 `>` 被当成标签结束），这里锁住边界本身。
    #[test]
    fn step_buttons_disable_at_both_ends() {
        assert!(prev_disabled(0));
        assert!(!prev_disabled(1));
        assert!(next_disabled(2, 3), "最后一步");
        assert!(!next_disabled(1, 3));
        assert!(!next_disabled(0, 2));
        assert!(next_disabled(0, 1), "只有一步：两颗都不可用");
        assert!(prev_disabled(0) && next_disabled(0, 0), "空时间轴");
    }

    /// `setMatchReplayStep`：越界夹回两端（方向键 / 跳回合 / 上一步下一步都经这里），空时间轴不写游标。
    #[test]
    fn step_target_clamps_and_skips_empty_timelines() {
        assert_eq!(step_target(-1, 3), Some(0));
        assert_eq!(step_target(3, 3), Some(2));
        assert_eq!(step_target(1, 3), Some(1));
        assert_eq!(step_target(0, 0), None);
        assert_eq!(step_target(5, 0), None);
    }

    /// `tickMatchReplayPlay`：900 ms 一步走到最后一步即停；行被折叠或时间轴为空立刻停。
    #[test]
    fn auto_play_walks_to_the_last_step_then_stops() {
        let mut cur = 0;
        let mut walked = Vec::new();
        while let Some(next) = tick_step(true, 3, cur) {
            walked.push(next);
            cur = next;
        }
        assert_eq!(walked, vec![1, 2]);
        assert_eq!(tick_step(true, 3, 2), None, "已在最后一步");
        assert_eq!(tick_step(false, 3, 0), None, "行已折叠");
        assert_eq!(tick_step(true, 0, 0), None, "空时间轴");
        assert_eq!(tick_step(true, 1, 0), None, "只有一步");
    }
}
