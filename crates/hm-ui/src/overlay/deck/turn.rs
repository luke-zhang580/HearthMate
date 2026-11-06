//! 回合行 `#turn-line`（§6.2 行 3）与回合秒表（TS `deck.ts` 的 `renderTurnLine`、`overlayHud.ts` 640–777 的
//! `updateTurnElapsed` / `ensureTurnElapsedTimer`）。
//!
//! 回合行只看 `game.{result, myTurn}`、宿主 `DeckPanelVM.turnNo`（「回合 N」，半回合已折算）与秒表开关，不连累主列表
//! （TS docs/12 §4.4 单列指纹，这里本来就是独立 Memo）。秒表读墙钟，宿主口径里没有（VM 是本帧事实的纯函数），只能前端走：定时器对齐回合 / 对局起点的整秒
//! 边界逐跳（TS `turnTickDelayMs`），局外 / 关计时 / 面板不跟帧时停；每跳只改文本节点与几个属性（R7-X2：不重建子节点，
//! 矩形上报的 MutationObserver 不因秒表整表重采），进度条只写 `--p`（CSSOM `setProperty`，同 TS）。

use std::time::Duration;

use hm_contract::types::UiText;
use leptos::prelude::*;

use super::super::ctx::PanelName;
use super::super::geometry::turn_progress_scale;
use super::super::layout::request_refit;
use super::{follow, DeckEnv};
use crate::i18n::Tr;
use crate::overlay::frame::OvlGame as GameVM;
use crate::pages::tip_kv_attrs;
use crate::ui_text;

/// 回合预算（TS `TURN_BUDGET_SEC`）。
const TURN_BUDGET_SEC: f64 = 75.0;
/// 预警档：最后 20 秒（TS `TURN_ROPE_WARN_SEC`）。
const TURN_ROPE_WARN_SEC: f64 = 20.0;
/// 读数上限：一个回合到不了 15 分钟、一局到不了 3 小时；超过说明起点来自旧帧（回放）或墙钟跳变，读数不可信，
/// 不显示（两个都不可信时整个秒表不挂）。
const TURN_CLOCK_CAP_SEC: f64 = 900.0;
const MATCH_CLOCK_CAP_SEC: f64 = 10_800.0;

/// 回合行左段（TS `turnLineMode` 三态）。
#[derive(Clone, Debug, PartialEq, Default)]
enum TurnHead {
    /// 局外且无结果：不出字
    #[default]
    Idle,
    /// 结算态：`turn-result win|loss|draw`，永远带字
    Result { tone: &'static str, text: String },
    /// 局内：「回合 N」+「我方回合 / 对方回合」
    Turn { no: String, who: String, mine: bool },
}

/// 回合行的一次渲染结果。
#[derive(Clone, Debug, PartialEq, Default)]
struct TurnModel {
    head: TurnHead,
    /// `#turn-line.mine`：我方回合，或结算为胜
    mine: bool,
    /// 有秒表（TS `turnElapsedShouldShow`）
    clock: bool,
}

impl TurnModel {
    /// 回合行的「形」：有没有字、有没有秒表。它变了正文可用高度就变，[`TurnLine`] 排一次卡组正文 zoom 适配
    /// （w4-parity-audit-b #58）；回合号 / 我方对方 / 结果文案变了不算（只改字，不改行高）。
    fn shape(&self) -> (bool, bool) {
        (self.head != TurnHead::Idle, self.clock)
    }
}

/// 宿主时间戳的 JS 真值判定（`g.turnStartedAt || g.matchStartedAt`：缺省与 0 都算没有）。
fn stamp(v: Option<i64>) -> Option<i64> {
    v.filter(|t| *t != 0)
}

/// 有起点且距 `now` 不超过 `cap_sec` 秒的起点（时钟回拨的负值照常算数，读数按 0）。
fn fresh(now: f64, v: Option<i64>, cap_sec: f64) -> Option<i64> {
    stamp(v).filter(|t| now - *t as f64 <= cap_sec * 1000.0)
}

/// TS `renderTurnLine` 的结构部分（`turnLineMode` + 结果色档 + 秒表有无）。回合档读宿主 `DeckPanelVM.turnNo`
/// （`turn_no`：宿主只在没有结算结果、对局中且 TURN > 0 时给，「回合 N」的 N 已按游戏回合折算），「我方 / 对方回合」
/// 与 `mine` 仍读 `game.myTurn`。秒表要有一个距 `now` 未超读数上限的起点。
fn turn_model(
    tr: Tr,
    lang: &str,
    g: &GameVM,
    turn_no: Option<&UiText>,
    show_timer: bool,
    now: f64,
) -> TurnModel {
    let clock = show_timer
        && g.in_game
        && (fresh(now, g.turn_started_at, TURN_CLOCK_CAP_SEC).is_some()
            || fresh(now, g.match_started_at, MATCH_CLOCK_CAP_SEC).is_some());
    if let Some(result) = g.result.as_deref().filter(|r| !r.is_empty()) {
        let tone = match result {
            "WON" => "win",
            "LOST" => "loss",
            _ => "draw",
        };
        return TurnModel {
            head: TurnHead::Result {
                tone,
                text: tr.enum_or_empty("result", Some(result)),
            },
            mine: result == "WON",
            clock,
        };
    }
    if let Some(no) = turn_no {
        return TurnModel {
            head: TurnHead::Turn {
                no: ui_text::render(tr, no, lang),
                who: tr.get(if g.my_turn {
                    "overlay.myTurn"
                } else {
                    "overlay.oppTurn"
                }),
                mine: g.my_turn,
            },
            mine: g.my_turn,
            clock,
        };
    }
    TurnModel {
        head: TurnHead::Idle,
        mine: false,
        clock,
    }
}

/// `shared/format.ts` 的 `formatMmSs`：`m:ss`，满小时 `h:mm:ss`（负数按 0）。
pub(super) fn format_mm_ss(total_sec: f64) -> String {
    let sec = if total_sec.is_finite() && total_sec > 0.0 {
        total_sec.floor() as i64
    } else {
        0
    };
    let (h, m, s) = (sec / 3600, (sec % 3600) / 60, sec % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// 秒表色档（TS `turnTimerTone`）：≥ 75 s 超时、最后 20 s 预警。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum TimerTone {
    #[default]
    Ok,
    Warn,
    Rope,
}

fn turn_timer_tone(elapsed_sec: f64) -> TimerTone {
    if elapsed_sec >= TURN_BUDGET_SEC {
        TimerTone::Rope
    } else if elapsed_sec >= TURN_BUDGET_SEC - TURN_ROPE_WARN_SEC {
        TimerTone::Warn
    } else {
        TimerTone::Ok
    }
}

/// 回合进度条百分比（TS `turnProgressPct`：0–100 整数，超时封顶；`Math.round` = 加 0.5 取下整）。
fn turn_progress_pct(elapsed_sec: f64) -> f64 {
    if !elapsed_sec.is_finite() || elapsed_sec <= 0.0 {
        return 0.0;
    }
    (elapsed_sec / TURN_BUDGET_SEC * 100.0 + 0.5)
        .floor()
        .clamp(0.0, 100.0)
}

/// 下一跳的延时（TS `turnTickDelayMs`）：对齐起点的整秒边界，异常值回落 1000 ms。
fn turn_tick_delay_ms(now: f64, started_at: Option<i64>) -> f64 {
    let base = started_at.filter(|t| *t > 0).map_or(0.0, |t| t as f64);
    let d = now - base;
    let phase = d % 1000.0 + if d < 0.0 { 1000.0 } else { 0.0 };
    let delay = 1000.0 - phase;
    if delay <= 0.0 || delay > 1000.0 {
        1000.0
    } else {
        delay
    }
}

/// TS `tLabel`：带占位的文案模板 → 键值表的「键」（去掉 `{ph}` 与句尾 `×`，修剪；去光了就用原文）。
pub(super) fn t_label(raw: &str, ph: &str) -> String {
    let stripped = raw.replace(&format!("{{{ph}}}"), "");
    let tail = stripped.trim_end();
    let tail = tail.strip_suffix('×').unwrap_or(tail);
    let label = tail.trim();
    if label.is_empty() {
        raw.to_owned()
    } else {
        label.to_owned()
    }
}

/// 秒表一跳的读数（TS `updateTurnElapsed` 局内分支）。
#[derive(Clone, Debug, PartialEq, Default)]
struct ClockModel {
    /// 对局总时长（有未超上限的对局起点才有）
    match_text: Option<String>,
    /// 本回合（有未超上限的回合起点才有）
    turn_text: Option<String>,
    tone: TimerTone,
    /// 进度条 `--p`（0–1）
    bar: f64,
}

fn clock_model(now: f64, turn_at: Option<i64>, match_at: Option<i64>) -> ClockModel {
    let since = |t: i64| (now - t as f64) / 1000.0;
    let match_text = fresh(now, match_at, MATCH_CLOCK_CAP_SEC).map(|t| format_mm_ss(since(t)));
    let Some(t) = fresh(now, turn_at, TURN_CLOCK_CAP_SEC) else {
        return ClockModel {
            match_text,
            ..ClockModel::default()
        };
    };
    let sec = since(t);
    ClockModel {
        match_text,
        turn_text: Some(format_mm_ss(sec)),
        tone: turn_timer_tone(sec),
        bar: turn_progress_scale(turn_progress_pct(sec)),
    }
}

/// 秒表的 class（TS `setClassIfChanged` 写的 `warn` / `rope`）。
const fn elapsed_class(tone: TimerTone) -> &'static str {
    match tone {
        TimerTone::Ok => "turn-elapsed",
        TimerTone::Warn => "turn-elapsed warn",
        TimerTone::Rope => "turn-elapsed rope",
    }
}

/// 进度条轨道的 class（同上）。
const fn progress_class(tone: TimerTone) -> &'static str {
    match tone {
        TimerTone::Ok => "turn-progress",
        TimerTone::Warn => "turn-progress warn",
        TimerTone::Rope => "turn-progress rope",
    }
}

/// `#turn-line`：结果 / 回合两段 + 秒表。节点常驻（`overlay.html` 里就有）；面板不跟帧时停在最后一次。
#[component]
pub(super) fn TurnLine(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let model = follow(live, move || {
        let show_timer = ctx
            .frame
            .settings
            .with(|s| s.as_ref().is_some_and(|s| s.show_timer));
        ctx.frame.lang.with(|lang| {
            ctx.frame.deck_panel.with(|p| {
                let turn_no = p.as_ref().and_then(|p| p.turn_no.as_ref());
                ctx.frame.game.with(|g| {
                    g.as_ref()
                        .map(|g| turn_model(tr, lang, g, turn_no, show_timer, js_sys::Date::now()))
                        .unwrap_or_default()
                })
            })
        })
    });
    let clock_on = Memo::new(move |_| model.with(|m| m.clock));
    // 回合行出没 / 秒表出没改变正文可用高度：排一次正文 zoom 适配（w4-parity-audit-b #58；TS 每次整建都
    // `enqueueZoom`，固定高度的面板不重算会裁掉末行或留空）
    let line_shape = Memo::new(move |_| model.with(TurnModel::shape));
    Effect::new(move |_| {
        crate::state::track_value(&line_shape);
        request_refit(PanelName::Deck);
    });
    let class = move || {
        if model.with(|m| m.mine) {
            "panel-turn mine"
        } else {
            "panel-turn"
        }
    };
    let head = move || {
        model.with(|m| match &m.head {
            TurnHead::Idle => ().into_any(),
            TurnHead::Result { tone, text } => {
                let cls = format!("turn-result {tone}");
                view! { <span class=cls>{text.clone()}</span> }.into_any()
            }
            TurnHead::Turn { no, who, mine } => {
                let who_cls = if *mine { "turn-who mine" } else { "turn-who" };
                view! {
                    <span class="turn-no">{no.clone()}</span>
                    <span class=who_cls>{who.clone()}</span>
                }
                .into_any()
            }
        })
    };
    let clock = move || clock_on.get().then(|| view! { <TurnClock env=env/> });
    view! { <div class=class id="turn-line">{head}{clock}</div> }
}

/// 秒表 `#turn-elapsed` + 进度条 `.turn-progress > #turn-progress`（只在回合行有秒表时挂上）。
#[component]
fn TurnClock(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let stamps = follow(live, move || {
        ctx.frame.game.with(|g| {
            g.as_ref()
                .map(|g| (stamp(g.turn_started_at), stamp(g.match_started_at)))
                .unwrap_or_default()
        })
    });
    let now = RwSignal::new(js_sys::Date::now());
    let clock = Memo::new(move |_| {
        let (turn_at, match_at) = stamps.get();
        clock_model(now.get(), turn_at, match_at)
    });

    // 逐跳定时器：起点变了（新回合）立刻刷一次并重新对齐；面板不跟帧时停（TS 局外 / 关计时自停，O-16）
    let handle = StoredValue::new(None::<crate::timers::Timer>);
    let anchor = Memo::new(move |_| stamps.with(|(t, m)| t.or(*m)));
    Effect::new(move |_| {
        stamps.track();
        let on = live.get();
        if let Some(h) = handle.try_get_value().flatten() {
            h.clear();
            handle.set_value(None);
        }
        if on {
            now.set(js_sys::Date::now());
            schedule_tick(now, anchor, live, handle);
        }
    });
    on_cleanup(move || {
        if let Some(h) = handle.try_get_value().flatten() {
            h.clear();
        }
    });

    // 进度条只写 `--p`（TS：内联 transform 会压住 CSS，留自定义属性一份）；值没变不写
    let bar = NodeRef::<leptos::html::I>::new();
    Effect::new(move |prev: Option<Option<String>>| {
        let p = to_fixed4(clock.with(|c| c.bar));
        // 节点还没挂上：不记账，挂上后（NodeRef 通知）照常写第一次
        let el = bar.get()?;
        if prev.flatten().as_deref() != Some(p.as_str()) {
            let _set = el.style().set_property("--p", &p);
        }
        Some(p)
    });

    let lang = ctx.frame.lang;
    let shape = Memo::new(move |_| clock.with(|c| (c.match_text.is_some(), c.turn_text.is_some())));
    let data_shape = move || {
        let (m, t) = shape.get();
        lang.with(|l| {
            format!(
                "{}{}|{l}",
                if m { "m" } else { "" },
                if t { "t" } else { "" }
            )
        })
    };
    let data_sig = move || {
        clock.with(|c| lang.with(|l| format!("{}|{l}", c.match_text.as_deref().unwrap_or(""))))
    };
    // 键值表：对局钟一行（有才给）+ 回合预算一行，标题是预算说明（三条孤儿键）
    let tip = Memo::new(move |_| {
        let mut rows = Vec::with_capacity(2);
        if let Some(m) = clock.with(|c| c.match_text.clone()) {
            rows.push((t_label(&tr.get("overlay.matchClock"), "t"), m));
        }
        rows.push((
            tr.get("overlay.turnRope"),
            format!("{}s", TURN_BUDGET_SEC as i64),
        ));
        tip_kv_attrs(&rows).unwrap_or_default()
    });
    let tone = Memo::new(move |_| clock.with(|c| c.tone));
    let parts = move || {
        let (m, t) = shape.get();
        let match_part = m.then(|| {
            view! { <span data-part="match">{move || clock.with(|c| c.match_text.clone().unwrap_or_default())}</span> }
        });
        let turn_part = t.then(|| {
            view! {
                <svg class="ic" aria-hidden="true">
                    <use href="#i-timer"></use>
                </svg>
                <span data-part="turn">{move || clock.with(|c| c.turn_text.clone().unwrap_or_default())}</span>
            }
        });
        (match_part, turn_part)
    };
    view! {
        <span
            id="turn-elapsed"
            class=move || elapsed_class(tone.get())
            data-shape=data_shape
            data-sig=data_sig
            data-tip-kv=move || tip.with(|t| t.0.clone())
            data-tip-title=tr.t("overlay.turnBudgetTip")
            title=move || tip.with(|t| t.1.clone())
        >
            {parts}
        </span>
        <div class=move || progress_class(tone.get())>
            <i id="turn-progress" node_ref=bar></i>
        </div>
    }
}

/// 进度条值的 `toFixed(4)`（W-7：走 JS `Number#toFixed`，不链 Rust 浮点格式化）。
fn to_fixed4(x: f64) -> String {
    js_sys::Number::from(x)
        .to_fixed(4)
        .map(String::from)
        .unwrap_or_default()
}

/// 排下一跳：到点记一次墙钟；仍该走就接着排。窗口 / 组件已销毁时信号读写都是 `try_*`，不 panic。
fn schedule_tick(
    now: RwSignal<f64>,
    anchor: Memo<Option<i64>>,
    live: Memo<bool>,
    handle: StoredValue<Option<crate::timers::Timer>>,
) {
    let Some(start) = anchor.try_get_untracked() else {
        return;
    };
    let delay = turn_tick_delay_ms(js_sys::Date::now(), start);
    let tick = move || {
        handle.set_value(None);
        if now.try_set(js_sys::Date::now()).is_some() {
            return;
        }
        if live.try_get_untracked() == Some(true) {
            schedule_tick(now, anchor, live, handle);
        }
    };
    if let Ok(h) = crate::timers::timeout(tick, Duration::from_millis(delay as u64)) {
        handle.set_value(Some(h));
    }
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

    /// hm-core `deck_panel` 1778–1782 的 `formatMmSs` 向量（同一份 TS `shared/format.ts`）。
    #[test]
    fn format_mm_ss_matches_ts() {
        assert_eq!(format_mm_ss(0.0), "0:00");
        assert_eq!(format_mm_ss(65.0), "1:05");
        assert_eq!(format_mm_ss(65.9), "1:05");
        assert_eq!(format_mm_ss(-3.0), "0:00");
        assert_eq!(format_mm_ss(3600.0), "1:00:00");
        assert_eq!(format_mm_ss(3661.0), "1:01:01");
        assert_eq!(format_mm_ss(f64::NAN), "0:00");
    }

    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn timer_tone_progress_and_tick_alignment() {
        assert_eq!(turn_timer_tone(10.0), TimerTone::Ok);
        assert_eq!(turn_timer_tone(55.0), TimerTone::Warn);
        assert_eq!(turn_timer_tone(75.0), TimerTone::Rope);
        assert!(near(turn_progress_pct(0.0), 0.0));
        assert!(near(turn_progress_pct(37.5), 50.0));
        assert!(near(turn_progress_pct(0.37), 0.0));
        assert!(near(turn_progress_pct(0.38), 1.0), "Math.round 半数进位");
        assert!(near(turn_progress_pct(200.0), 100.0));
        // 对齐起点整秒边界：起点 1000、此刻 3250 → 还差 750
        assert!(near(turn_tick_delay_ms(3250.0, Some(1000)), 750.0));
        assert!(near(turn_tick_delay_ms(3000.0, Some(1000)), 1000.0));
        // 无起点按 0 对齐；时钟在起点之前（时钟回拨）照样落在 (0, 1000]
        assert!(near(turn_tick_delay_ms(2400.0, None), 600.0));
        assert!(near(turn_tick_delay_ms(800.0, Some(1000)), 200.0));
    }

    /// 宿主 `DeckPanelVM.turnNo`（hm-core `turn_no`：TURN 5 = 第 3 回合）。
    fn turn_no(n: &str) -> UiText {
        UiText::with_vars("overlay.turn", [("n", UiText::raw(n))])
    }

    /// overlayDeckDom ⑥「回合行跟着更新」+ overlaySoloSettleDom 的结果行档位。回合档读宿主 `turnNo`（半回合折算在
    /// 宿主 `turn_no_only_in_game_without_result` 锁），前端不再自己折算。
    #[test]
    fn turn_model_three_modes() {
        let tr = tr_with(&[
            ("overlay.turn", "回合 {n}"),
            ("overlay.myTurn", "我方回合"),
            ("overlay.oppTurn", "对方回合"),
            ("result.WON", "胜利"),
            ("result.LOST", "失败"),
        ]);
        let now = 1_758_600_060_000.0;
        // `game.turn` 不在悬浮层投影里（回合数只读宿主 `turnNo`，前端结构上无从补算）
        let turn = GameVM {
            in_game: true,
            my_turn: false,
            ..GameVM::default()
        };
        let no = turn_no("3");
        let m = turn_model(tr, "zh-CN", &turn, Some(&no), false, now);
        assert_eq!(
            m.head,
            TurnHead::Turn {
                no: "回合 3".to_owned(),
                who: "对方回合".to_owned(),
                mine: false
            }
        );
        assert!(!m.mine && !m.clock);

        let won = GameVM {
            result: Some("WON".to_owned()),
            ..GameVM::default()
        };
        let m = turn_model(tr, "zh-CN", &won, None, true, now);
        assert_eq!(
            m.head,
            TurnHead::Result {
                tone: "win",
                text: "胜利".to_owned()
            }
        );
        assert!(m.mine, "胜局回合行走 mine 档");
        assert!(!m.clock, "局外不出秒表");
        let lost = GameVM {
            result: Some("LOST".to_owned()),
            ..GameVM::default()
        };
        assert!(matches!(
            turn_model(tr, "zh-CN", &lost, None, false, now).head,
            TurnHead::Result { tone: "loss", .. }
        ));
        let tied = GameVM {
            result: Some("TIED".to_owned()),
            ..GameVM::default()
        };
        assert!(matches!(
            turn_model(tr, "zh-CN", &tied, None, false, now).head,
            TurnHead::Result { tone: "draw", .. }
        ));

        // 局内 turn 0（调度前）：不出字；有对局起点且开了计时 → 有秒表
        let mull = GameVM {
            in_game: true,
            match_started_at: Some(1_758_600_000_000),
            ..GameVM::default()
        };
        let m = turn_model(tr, "zh-CN", &mull, None, true, now);
        assert_eq!(m.head, TurnHead::Idle);
        assert!(m.clock);
        // 起点为 0 按没有算（JS 真值）
        let zero = GameVM {
            in_game: true,
            turn_started_at: Some(0),
            ..GameVM::default()
        };
        assert!(!turn_model(tr, "zh-CN", &zero, None, true, now).clock);
        // 局内但宿主没给 turnNo（旧宿主 / 结算前一帧）：不出回合字，不在前端补算
        assert_eq!(
            turn_model(tr, "zh-CN", &turn, None, false, now).head,
            TurnHead::Idle
        );
    }

    #[test]
    fn clock_model_reads_both_stamps() {
        let m = clock_model(100_000.0, Some(40_000), Some(10_000));
        assert_eq!(m.match_text.as_deref(), Some("1:30"));
        assert_eq!(m.turn_text.as_deref(), Some("1:00"));
        assert_eq!(m.tone, TimerTone::Warn);
        assert!((m.bar - 0.8).abs() < 1e-9);
        let only_match = clock_model(100_000.0, None, Some(10_000));
        assert_eq!(only_match.turn_text, None);
        assert_eq!(only_match.tone, TimerTone::Ok);
        assert!((only_match.bar).abs() < 1e-9);
    }

    /// 回放旧帧（起点在几十天前）不出现「1053:59:23」：超上限的读数不显示，两个都超时整个秒表不挂；上限两侧各取
    /// 一点，真实长局照常走到小时。
    #[test]
    fn stale_stamps_hide_readings() {
        let s = 1_000_000_000_i64;
        let at = |sec: i64| (s + sec * 1000) as f64;
        let edge = clock_model(at(900), Some(s), Some(s));
        assert_eq!(edge.turn_text.as_deref(), Some("15:00"));
        assert_eq!(edge.tone, TimerTone::Rope);
        let stale = clock_model(at(901), Some(s), Some(s));
        assert_eq!(stale.turn_text, None);
        assert_eq!(stale.match_text.as_deref(), Some("15:01"));
        assert_eq!(stale.tone, TimerTone::Ok, "旧帧不报超时");
        assert!(stale.bar.abs() < 1e-9);
        let long = clock_model(at(10_800), None, Some(s));
        assert_eq!(long.match_text.as_deref(), Some("3:00:00"));
        let replay = clock_model(at(3_794_363), Some(s), Some(s));
        assert_eq!((replay.match_text, replay.turn_text), (None, None));

        let tr = Tr::default();
        let game = GameVM {
            in_game: true,
            turn_started_at: Some(s),
            match_started_at: Some(s),
            ..GameVM::default()
        };
        let clock = |now: f64| turn_model(tr, "zh-CN", &game, None, true, now).clock;
        assert!(clock(at(901)), "对局钟还在上限内");
        assert!(clock(at(10_800)));
        assert!(!clock(at(10_801)), "两个读数都超上限：不挂秒表");
        assert!(clock(at(-30)), "时钟回拨照常挂");
    }

    #[test]
    fn t_label_strips_placeholder_and_tail_cross() {
        assert_eq!(t_label("对局 {t}", "t"), "对局");
        assert_eq!(t_label("Match {t}", "t"), "Match");
        assert_eq!(t_label("前四 ×{n}", "n"), "前四");
        assert_eq!(t_label("Top 4 ×{n}", "n"), "Top 4");
        assert_eq!(t_label("{n}", "n"), "{n}", "去光了用原文");
    }

    /// #58：回合行的「有无字 / 有无秒表」变了（形变，排一次卡组面板正文 zoom 适配）；只换回合号 / 我方对方 / 结果文案、
    /// 我方高亮时形不变（不多排适配）。
    #[test]
    fn turn_line_shape_changes_only_with_text_or_clock_presence() {
        let turn = |no: &str, mine: bool, clock: bool| TurnModel {
            head: TurnHead::Turn {
                no: no.to_owned(),
                who: if mine { "我方回合" } else { "对方回合" }.to_owned(),
                mine,
            },
            mine,
            clock,
        };
        let idle = TurnModel::default();
        assert_eq!(idle.shape(), (false, false));
        assert_eq!(turn("回合 3", true, true).shape(), (true, true));
        assert_eq!(
            turn("回合 3", true, true).shape(),
            turn("回合 4", false, true).shape(),
            "只换字不变形"
        );
        assert_ne!(
            turn("回合 3", true, true).shape(),
            turn("回合 3", true, false).shape(),
            "秒表出没"
        );
        let result = TurnModel {
            head: TurnHead::Result {
                tone: "win",
                text: "胜利".to_owned(),
            },
            mine: true,
            clock: false,
        };
        assert_eq!(result.shape(), turn("回合 9", false, false).shape());
        assert_ne!(result.shape(), idle.shape(), "结算出字");
        assert_eq!(
            TurnModel {
                clock: true,
                ..TurnModel::default()
            }
            .shape(),
            (false, true)
        );
    }

    #[test]
    fn tone_classes() {
        assert_eq!(elapsed_class(TimerTone::Ok), "turn-elapsed");
        assert_eq!(elapsed_class(TimerTone::Rope), "turn-elapsed rope");
        assert_eq!(progress_class(TimerTone::Warn), "turn-progress warn");
    }

    /* ── r15-test-ledger：删悬浮层 TS 前补齐的逐点向量（docs/archive/rust-ts-test-ledger.md G01 / G08 / G18） ── */

    /// overlayCounters「回合计时预算：75 秒拉绳、最后 20 秒预警、进度封顶」逐点（G01：上面
    /// `timer_tone_progress_and_tick_alignment` 只取了 10 / 55 / 75，这里补 54.9 / 74.9 两个边界与 -5 / NaN）。
    #[test]
    fn budget_tone_and_progress_boundaries_match_ts() {
        assert!(near(TURN_BUDGET_SEC, 75.0));
        assert_eq!(turn_timer_tone(0.0), TimerTone::Ok);
        assert_eq!(turn_timer_tone(54.9), TimerTone::Ok);
        assert_eq!(turn_timer_tone(55.0), TimerTone::Warn);
        assert_eq!(turn_timer_tone(74.9), TimerTone::Warn);
        assert_eq!(turn_timer_tone(75.0), TimerTone::Rope);
        assert!(near(turn_progress_pct(-5.0), 0.0));
        assert!(near(turn_progress_pct(f64::NAN), 0.0));
        assert!(near(turn_progress_pct(37.5), 50.0));
        assert!(near(turn_progress_pct(200.0), 100.0));
    }

    /// overlayFp「turnTickDelayMs：对齐 startedAt 的整秒边界；跨秒瞬间恰好翻转」原样的向量（G08）：真实量级的起点、
    /// 差 1 ms 到边界、起点 0 与缺省同为墙钟整秒、时钟回拨落在 (0, 1000]、逐跳累加 5 跳不漂移。
    #[test]
    fn tick_delay_matches_ts_vectors_and_never_drifts() {
        let start: i64 = 1_700_000_000_123;
        let s = 1_700_000_000_123.0_f64;
        assert!(near(turn_tick_delay_ms(s + 400.0, Some(start)), 600.0));
        assert!(near(turn_tick_delay_ms(s + 3000.0, Some(start)), 1000.0));
        assert!(near(turn_tick_delay_ms(s + 999.0, Some(start)), 1.0));
        assert!(near(turn_tick_delay_ms(1_000_250.0, None), 750.0));
        assert!(near(turn_tick_delay_ms(1_000_250.0, Some(0)), 750.0));
        let back = turn_tick_delay_ms(s - 300.0, Some(start));
        assert!(back > 0.0 && back <= 1000.0, "{back}");
        let mut now = s + 1.0;
        for _ in 0..5 {
            now += turn_tick_delay_ms(now, Some(start));
            assert!(near((now - s) % 1000.0, 0.0), "{now}");
        }
    }

    /// overlayFp「turnTimerShouldRun：局外 / 关计时 / 无起点都停，其余活」（G18）：hm-ui 没有同名纯函数，秒表组件
    /// `TurnClock` 只在 `TurnModel.clock` 为真时挂上（`TurnLine` 的 `clock_on`），定时器随组件卸载清掉；这里按 TS 的
    /// 六个向量锁 `turn_model` 的 `clock` 位。
    #[test]
    fn clock_gate_ports_turn_timer_should_run() {
        let tr = Tr::default();
        let game = |in_game: bool, turn_at: Option<i64>, match_at: Option<i64>| GameVM {
            in_game,
            turn_started_at: turn_at,
            match_started_at: match_at,
            ..GameVM::default()
        };
        let clock = |g: &GameVM, show_timer: bool| {
            turn_model(tr, "zh-CN", g, None, show_timer, 6_000.0).clock
        };
        assert!(clock(&game(true, Some(5), None), true));
        assert!(clock(&game(true, None, Some(5)), true));
        assert!(!clock(&game(false, Some(5), None), true), "局外");
        assert!(!clock(&game(true, Some(5), None), false), "关计时");
        assert!(!clock(&game(true, None, None), true), "无起点");
        assert!(
            !clock(&game(true, Some(0), None), true),
            "起点 0 与缺省同为没有（JS 真值）"
        );
    }
}
