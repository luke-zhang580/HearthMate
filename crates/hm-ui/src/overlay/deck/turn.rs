//! 回合行 #turn-line 与墙钟驱动的回合秒表。
//!
//!
//! 回合行只看 `game.{result, myTurn}`、宿主 `DeckPanelVM.turnNo`（「回合 N」，半回合已折算）与秒表开关，不连累主列表
//! （使用独立 Memo）。秒表读墙钟：定时器对齐回合或对局起点的整秒
//! 边界逐跳，局外 / 关计时 / 面板不跟帧时停；每跳只改文本节点与几个属性（不重建子节点，
//! 矩形上报的 MutationObserver 不因秒表整表重采），进度条只经 CSSOM 写 --p。

use std::time::Duration;

use hm_contract::jsfmt::format_mm_ss;
use hm_contract::types::UiText;
use leptos::prelude::*;

use crate::state::AnyMemo as Memo;

use super::super::ctx::PanelName;
use super::super::geometry::turn_progress_scale;
use super::super::layout::request_refit;
use super::{follow, DeckEnv};
use crate::i18n::Tr;
use crate::overlay::frame::OvlGame as GameVM;
use crate::pages::tip_kv_attrs;
use crate::ui_text;

/// 回合预算。
const TURN_BUDGET_SEC: f64 = 75.0;
/// 预警档：最后 20 秒。
const TURN_ROPE_WARN_SEC: f64 = 20.0;
/// 读数上限：一个回合到不了 15 分钟、一局到不了 3 小时；超过说明起点来自旧帧（回放）或墙钟跳变，读数不可信，
/// 不显示（两个都不可信时整个秒表不挂）。
const TURN_CLOCK_CAP_SEC: f64 = 900.0;
const MATCH_CLOCK_CAP_SEC: f64 = 10_800.0;

/// 回合行左段的三种显示模式。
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
    /// 有秒表
    clock: bool,
}

impl TurnModel {
    /// 回合行的「形」：有没有字、有没有秒表。它变了正文可用高度就变，[`TurnLine`] 排一次卡组正文 zoom 适配
    /// 回合号、所属方或结果文案变化只改文字，不算行高变化。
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

/// 回合行结构：模式、结果色档与秒表显隐。回合档读宿主 DeckPanelVM.turnNo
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

/// 秒表色档：≥ 75 s 超时、最后 20 s 预警。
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

/// 回合进度百分比：0–100 整数、超时封顶；按 Math.round 的半数向正无穷取整。
fn turn_progress_pct(elapsed_sec: f64) -> f64 {
    if !elapsed_sec.is_finite() || elapsed_sec <= 0.0 {
        return 0.0;
    }
    (elapsed_sec / TURN_BUDGET_SEC * 100.0 + 0.5)
        .floor()
        .clamp(0.0, 100.0)
}

/// 下一跳的延时：对齐起点的整秒边界，异常值回落 1000 ms。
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

/// 带占位符模板转键值表标签：去掉占位符和句尾 ×，修剪后为空则回退原文。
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

/// 秒表一跳的局内读数。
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

/// 秒表 class：按色档附加 warn 或 rope。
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

use super::super::dom::{append_svg_ic, sync_attr, sync_text};

#[inline(never)]
fn sync_turn_head(line: &web_sys::Element, doc: &web_sys::Document, m: &TurnModel) {
    let cls = if m.mine {
        "panel-turn mine"
    } else {
        "panel-turn"
    };
    if line.class_name() != cls {
        line.set_class_name(cls);
    }
    let before = line.query_selector("#turn-elapsed").ok().flatten();
    match &m.head {
        TurnHead::Idle => {
            for sel in [".turn-result", ".turn-no", ".turn-who"] {
                if let Some(n) = line.query_selector(sel).ok().flatten() {
                    n.remove();
                }
            }
        }
        TurnHead::Result { tone, text } => {
            for sel in [".turn-no", ".turn-who"] {
                if let Some(n) = line.query_selector(sel).ok().flatten() {
                    n.remove();
                }
            }
            let r_cls = format!("turn-result {tone}");
            let res_el = line
                .query_selector(".turn-result")
                .ok()
                .flatten()
                .or_else(|| {
                    let el = doc.create_element("span").ok()?;
                    let _ = line.insert_before(&el, before.as_deref());
                    Some(el)
                });
            if let Some(el) = res_el {
                if el.class_name() != r_cls {
                    el.set_class_name(&r_cls);
                }
                sync_text(&el, text);
            }
        }
        TurnHead::Turn { no, who, mine } => {
            if let Some(n) = line.query_selector(".turn-result").ok().flatten() {
                n.remove();
            }
            let no_el = line.query_selector(".turn-no").ok().flatten().or_else(|| {
                let el = doc.create_element("span").ok()?;
                el.set_class_name("turn-no");
                let _ = line.insert_before(&el, before.as_deref());
                Some(el)
            });
            if let Some(el) = no_el {
                sync_text(&el, no);
            }
            let w_cls = if *mine { "turn-who mine" } else { "turn-who" };
            let who_el = line.query_selector(".turn-who").ok().flatten().or_else(|| {
                let el = doc.create_element("span").ok()?;
                let _ = line.insert_before(&el, before.as_deref());
                Some(el)
            });
            if let Some(el) = who_el {
                if el.class_name() != w_cls {
                    el.set_class_name(w_cls);
                }
                sync_text(&el, who);
            }
        }
    }
}

#[inline(never)]
fn sync_turn_clock(
    line: &web_sys::Element,
    doc: &web_sys::Document,
    tr: Tr,
    lang: &str,
    clock_on: bool,
    c: &ClockModel,
) {
    use wasm_bindgen::JsCast;
    if !clock_on {
        if let Some(el) = line.query_selector("#turn-elapsed").ok().flatten() {
            el.remove();
        }
        if let Some(el) = line.query_selector(".turn-progress").ok().flatten() {
            el.remove();
        }
        return;
    }
    let elapsed_el = line
        .query_selector("#turn-elapsed")
        .ok()
        .flatten()
        .or_else(|| {
            let el = doc.create_element("span").ok()?;
            el.set_id("turn-elapsed");
            let _ = line.append_child(&el);
            Some(el)
        });
    let prog_wrap = line
        .query_selector(".turn-progress")
        .ok()
        .flatten()
        .or_else(|| {
            let wrap = doc.create_element("div").ok()?;
            wrap.set_class_name("turn-progress");
            if let Ok(bar) = doc.create_element("i") {
                bar.set_id("turn-progress");
                let _ = wrap.append_child(&bar);
            }
            let _ = line.append_child(&wrap);
            Some(wrap)
        });
    if let Some(el) = elapsed_el {
        let e_cls = elapsed_class(c.tone);
        if el.class_name() != e_cls {
            el.set_class_name(e_cls);
        }
        let shape = format!(
            "{}{}|{lang}",
            if c.match_text.is_some() { "m" } else { "" },
            if c.turn_text.is_some() { "t" } else { "" }
        );
        let sig = format!("{}|{lang}", c.match_text.as_deref().unwrap_or(""));
        sync_attr(&el, "data-shape", Some(&shape));
        sync_attr(&el, "data-sig", Some(&sig));
        let mut rows = Vec::with_capacity(2);
        if let Some(ref m) = c.match_text {
            rows.push((t_label(&tr.get("overlay.matchClock"), "t"), m.clone()));
        }
        rows.push((
            tr.get("overlay.turnRope"),
            format!("{}s", TURN_BUDGET_SEC as i64),
        ));
        let (kv, title) = tip_kv_attrs(&rows).unwrap_or_default();
        sync_attr(&el, "data-tip-kv", Some(&kv));
        let budget_tip = tr.get("overlay.turnBudgetTip");
        sync_attr(&el, "data-tip-title", Some(&budget_tip));
        crate::tip::set_native_title(&el, Some(&title));

        let cur_match = el.query_selector("[data-part='match']").ok().flatten();
        match (c.match_text.as_deref(), cur_match) {
            (Some(txt), Some(node)) => sync_text(&node, txt),
            (Some(txt), None) => {
                if let Ok(node) = doc.create_element("span") {
                    let _ = node.set_attribute("data-part", "match");
                    node.set_text_content(Some(txt));
                    let _ = el.insert_before(&node, el.first_child().as_ref());
                }
            }
            (None, Some(node)) => node.remove(),
            (None, None) => {}
        }
        let cur_turn = el.query_selector("[data-part='turn']").ok().flatten();
        let cur_svg = el.query_selector(":scope > svg.ic").ok().flatten();
        match (c.turn_text.as_deref(), cur_turn) {
            (Some(txt), Some(node)) => sync_text(&node, txt),
            (Some(txt), None) => {
                if cur_svg.is_none() {
                    append_svg_ic(doc, &el, "#i-timer");
                }
                if let Ok(node) = doc.create_element("span") {
                    let _ = node.set_attribute("data-part", "turn");
                    node.set_text_content(Some(txt));
                    let _ = el.append_child(&node);
                }
            }
            (None, Some(node)) => {
                node.remove();
                if let Some(svg) = cur_svg {
                    svg.remove();
                }
            }
            (None, None) => {}
        }
    }
    if let Some(wrap) = prog_wrap {
        let p_cls = progress_class(c.tone);
        if wrap.class_name() != p_cls {
            wrap.set_class_name(p_cls);
        }
        if let Some(bar) = wrap
            .query_selector("#turn-progress")
            .ok()
            .flatten()
            .and_then(|n| n.dyn_into::<web_sys::HtmlElement>().ok())
        {
            let p = to_fixed4(c.bar);
            if bar.style().get_property_value("--p").ok().as_deref() != Some(p.as_str()) {
                let _ = bar.style().set_property("--p", &p);
            }
        }
    }
}

/// `#turn-line`：结果 / 回合两段 + 秒表。节点常驻；面板不跟帧时停在最后一次。
#[component]
pub(super) fn TurnLine(env: DeckEnv) -> impl IntoView {
    let DeckEnv { ctx, live, .. } = env;
    let tr = ctx.tr;
    let line_ref = NodeRef::<leptos::html::Div>::new();
    let now = RwSignal::new(js_sys::Date::now());
    let handle = StoredValue::new(None::<crate::timers::Timer>);
    let anchor_stamp = StoredValue::new(None::<i64>);

    let state = follow(live, move || {
        let show_timer = ctx
            .frame
            .settings
            .with(|s| s.as_ref().is_some_and(|s| s.show_timer));
        let lang = ctx.frame.lang.get();
        let (model, turn_at, match_at) = ctx.frame.deck_panel.with(|p| {
            let turn_no = p.as_ref().and_then(|p| p.turn_no.as_ref());
            ctx.frame.game.with(|g| {
                g.as_ref()
                    .map(|g| {
                        (
                            turn_model(tr, &lang, g, turn_no, show_timer, js_sys::Date::now()),
                            stamp(g.turn_started_at),
                            stamp(g.match_started_at),
                        )
                    })
                    .unwrap_or_default()
            })
        });
        (model, lang, turn_at, match_at)
    });

    crate::state::fx(
        move |prev_stamps: Option<(Option<i64>, Option<i64>, bool)>| {
            let (ref model, _, turn_at, match_at) = state.get();
            let active = live.get() && model.clock;
            let cur = (turn_at, match_at, active);
            if prev_stamps.as_ref() != Some(&cur) {
                anchor_stamp.set_value(turn_at.or(match_at));
                if let Some(h) = handle.try_get_value().flatten() {
                    h.clear();
                    handle.set_value(None);
                }
                if active {
                    now.set(js_sys::Date::now());
                    schedule_tick(now, anchor_stamp, live, handle);
                }
            }
            cur
        },
    );

    on_cleanup(move || {
        if let Some(h) = handle.try_get_value().flatten() {
            h.clear();
        }
    });

    crate::state::fx(move |prev_shape: Option<(bool, bool)>| {
        let (model, lang, turn_at, match_at) = state.get();
        let tick_now = if model.clock {
            now.get()
        } else {
            js_sys::Date::now()
        };
        let shape = model.shape();
        if prev_shape != Some(shape) {
            request_refit(PanelName::Deck);
        }
        if let (Some(el), Some(doc)) = (line_ref.get(), crate::bridge::document()) {
            let el: web_sys::Element = el.into();
            sync_turn_head(&el, &doc, &model);
            let cm = clock_model(tick_now, turn_at, match_at);
            sync_turn_clock(&el, &doc, tr, &lang, model.clock, &cm);
        }
        shape
    });

    view! { <div class="panel-turn" id="turn-line" node_ref=line_ref></div> }
}

/// 进度条值的 `toFixed(4)`（走 JS `Number#toFixed`，不链 Rust 浮点格式化）。
fn to_fixed4(x: f64) -> String {
    js_sys::Number::from(x)
        .to_fixed(4)
        .map(String::from)
        .unwrap_or_default()
}

/// 排下一跳：到点记一次墙钟；仍该走就接着排。窗口 / 组件已销毁时信号读写都是 `try_*`，不 panic。
fn schedule_tick(
    now: RwSignal<f64>,
    anchor: StoredValue<Option<i64>>,
    live: Memo<bool>,
    handle: StoredValue<Option<crate::timers::Timer>>,
) {
    let Some(start) = anchor.try_get_value() else {
        return;
    };
    let delay = turn_tick_delay_ms(js_sys::Date::now(), start);
    let tick = move || {
        handle.try_set_value(None);
        if now.try_set(js_sys::Date::now()).is_some() {
            return;
        }
        if live.try_get_untracked() == Some(true) {
            schedule_tick(now, anchor, live, handle);
        }
    };
    if let Some(h) = crate::timers::timeout(tick, Duration::from_millis(delay as u64)) {
        handle.try_set_value(Some(h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::tr_with;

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

    /// 回合行文本或秒表从无到有及从有到无时排 zoom；仅更换回合号、所属方或结果文案，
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

    /* ── 回合计时的边界、节拍与开关向量 ── */

    /// 75 秒回合预算与最后 20 秒预警的边界：
    /// 覆盖 54.9 / 55 / 74.9 / 75，以及负数、NaN 和超时封顶。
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

    /// 对齐 startedAt 整秒边界：真实量级起点、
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

    /// 局外、关闭计时或没有起点时停止；秒表组件
    /// TurnClock 仅在 TurnModel.clock 为真时挂载，卸载时清理定时器；这里以
    /// 六个向量验证 turn_model 的 clock 位。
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
