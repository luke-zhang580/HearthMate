//! 回合提示音（TS `overlay.ts` 2121–2163 `playTurnChime` + `main()` 里 `onState` 的触发判定）：轮到我方时 WebAudio 两声
//! （880 Hz / 1320 Hz 各 120 ms，间隔 140 ms），音量随设置（夹到 [0.1, 1]）。
//!
//! 谁来响（TS `ownsTurnSound`）：独立面板窗开着（`extraWindows`）时由独立卡组窗响；卡组窗还没就绪（`hs.extraDeckWindowReady`
//! 不为真）时由全屏层兜底；没开独立面板窗时只有全屏层响。首帧不响（TS `lastOverlayMyTurn` 取自首帧）。
//!
//! WebAudio 经 `js_sys::Reflect` 调（不加 web-sys 的 Audio* 特性，README「依赖白名单」惯例）。`AudioContext` 单例复用
//! （每回合 new + close 会反复建销音频线程）；挂起态（首次手势限制）先 `resume()`。任何一步失败都不打断悬浮层（TS
//! `catch {}`），只记一条控制台告警：用户开了提示音却没响时，日志里看得出是建不了 `AudioContext` 还是播放失败。

use std::cell::RefCell;

use hm_contract::types::{TURN_CHIME_VOLUME_MAX, TURN_CHIME_VOLUME_MIN};
use js_sys::{Array, Function, Reflect};
use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue};

use super::ctx::{OverlayCtx, PanelName};
use crate::bridge::call_js_method;

/// 音量（TS `turnChimeVolume`）：夹到 `[0.1, 1]`；NaN 按下限（`clamp` 不吞 NaN，单独判）。上下限取 hm-contract 的
/// [`TURN_CHIME_VOLUME_MIN`] / [`TURN_CHIME_VOLUME_MAX`]，与宿主设置净化（`SETTING_NUM_RANGES` 的 `turnSoundVolume`）同源。
pub(crate) fn turn_chime_volume(raw: f64) -> f64 {
    if raw.is_nan() {
        return TURN_CHIME_VOLUME_MIN;
    }
    raw.clamp(TURN_CHIME_VOLUME_MIN, TURN_CHIME_VOLUME_MAX)
}

/// 本窗口该不该响（TS `ownsTurnSound`）。
pub(crate) fn owns_turn_sound(
    solo: Option<PanelName>,
    extra_windows: bool,
    extra_deck_window_ready: bool,
) -> bool {
    if extra_windows {
        solo == Some(PanelName::Deck) || (solo.is_none() && !extra_deck_window_ready)
    } else {
        solo.is_none()
    }
}

/// 这一帧是不是「轮到我方」的上升沿（首帧前 / 首帧不算）。
pub(crate) fn turn_started(prev: Option<bool>, now: Option<bool>) -> bool {
    prev == Some(false) && now == Some(true)
}

thread_local! {
    /// 单例 `AudioContext`（构造失败时留空，下回再试）
    static CHIME_CTX: RefCell<Option<JsValue>> = const { RefCell::new(None) };
}

fn get(target: &JsValue, key: &str) -> Option<JsValue> {
    Reflect::get(target, &JsValue::from_str(key))
        .ok()
        .filter(|v| !v.is_undefined() && !v.is_null())
}

fn set(target: &JsValue, key: &str, value: &JsValue) -> Option<()> {
    Reflect::set(target, &JsValue::from_str(key), value)
        .ok()
        .filter(|ok| *ok)
        .map(|_| ())
}

fn call(target: &JsValue, method: &str, args: &[&JsValue]) -> Option<JsValue> {
    let list = Array::new();
    for a in args {
        list.push(a);
    }
    call_js_method(target, method, &list).ok()
}

/// `window.AudioContext || window.webkitAudioContext` 的单例。
fn audio_context() -> Option<JsValue> {
    if let Some(ctx) = CHIME_CTX.with_borrow(Clone::clone) {
        return Some(ctx);
    }
    let win: JsValue = web_sys::window()?.into();
    let Some(ctor) = get(&win, "AudioContext")
        .or_else(|| get(&win, "webkitAudioContext"))
        .and_then(|c| c.dyn_into::<Function>().ok())
    else {
        leptos::logging::warn!("[hm-ui] 回合提示音：WebView 没有 AudioContext");
        return None;
    };
    match Reflect::construct(&ctor, &Array::new()) {
        Ok(ctx) => {
            CHIME_CTX.with_borrow_mut(|slot| *slot = Some(ctx.clone()));
            Some(ctx)
        }
        Err(err) => {
            leptos::logging::warn!("[hm-ui] 回合提示音：AudioContext 建不了：{err:?}");
            None
        }
    }
}

/// `promise.catch(Boolean)`：`resume()` 的拒绝不冒成 unhandledrejection（TS `void ctx.resume()` 本会落致命横幅）。
fn swallow(promise: &JsValue) {
    let catcher = web_sys::window().and_then(|w| {
        let win: JsValue = w.into();
        get(&win, "Boolean")
    });
    if let Some(catcher) = catcher {
        let _handled = call(promise, "catch", &[&catcher]);
    }
}

fn beep(ctx: &JsValue, freq: f64, when: f64, volume: f64) -> Option<()> {
    let osc = call(ctx, "createOscillator", &[])?;
    let gain = call(ctx, "createGain", &[])?;
    set(&osc, "type", &JsValue::from_str("sine"))?;
    set(&get(&osc, "frequency")?, "value", &JsValue::from_f64(freq))?;
    set(&get(&gain, "gain")?, "value", &JsValue::from_f64(volume))?;
    call(&osc, "connect", &[&gain])?;
    call(&gain, "connect", &[&get(ctx, "destination")?])?;
    call(&osc, "start", &[&JsValue::from_f64(when)])?;
    call(&osc, "stop", &[&JsValue::from_f64(when + 0.12)])?;
    Some(())
}

/// 两声提示（TS `playTurnChime`）。
fn play_turn_chime(volume: f64) {
    let Some(ctx) = audio_context() else {
        return;
    };
    if get(&ctx, "state").and_then(|s| s.as_string()).as_deref() == Some("suspended") {
        if let Some(p) = call(&ctx, "resume", &[]) {
            swallow(&p);
        }
    }
    let played = get(&ctx, "currentTime")
        .and_then(|t| t.as_f64())
        .and_then(|t0| {
            let first = beep(&ctx, 880.0, t0, volume);
            let second = beep(&ctx, 1320.0, t0 + 0.14, volume);
            first.and(second)
        });
    if played.is_none() {
        leptos::logging::warn!("[hm-ui] 回合提示音：WebAudio 播放失败");
    }
}

/// 回合提示音的接线（壳根上调用一次）。
pub(crate) fn install(ctx: OverlayCtx) {
    let my_turn = Memo::new(move |_| {
        ctx.frame
            .game
            .with(|g| g.as_ref().map(|g| g.in_game && g.my_turn))
    });
    Effect::new(move |prev: Option<Option<bool>>| {
        let now = my_turn.get();
        if turn_started(prev.flatten(), now) {
            let volume = ctx.state.with_untracked(|s| {
                s.as_ref().and_then(|s| {
                    let ready = s.hs.extra_deck_window_ready.unwrap_or(false);
                    (s.settings.turn_sound
                        && owns_turn_sound(ctx.solo, s.settings.extra_windows, ready))
                    .then(|| turn_chime_volume(s.settings.turn_sound_volume))
                })
            });
            if let Some(volume) = volume {
                play_turn_chime(volume);
            }
        }
        now
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_is_clamped() {
        assert_eq!(turn_chime_volume(0.5), 0.5);
        assert_eq!(turn_chime_volume(0.0), 0.1);
        assert_eq!(turn_chime_volume(3.0), 1.0);
        assert_eq!(turn_chime_volume(f64::NAN), 0.1);
        // 上下限来自 hm-contract 单一来源；值不变（0.1 / 1）
        assert_eq!((TURN_CHIME_VOLUME_MIN, TURN_CHIME_VOLUME_MAX), (0.1, 1.0));
    }

    /// TS `ownsTurnSound`：独立卡组窗开着时由它响，没就绪时全屏层兜底；不开独立窗只有全屏层响。
    #[test]
    fn exactly_one_window_owns_the_chime() {
        assert!(owns_turn_sound(None, false, false));
        assert!(!owns_turn_sound(Some(PanelName::Deck), false, false));
        assert!(owns_turn_sound(Some(PanelName::Deck), true, true));
        assert!(owns_turn_sound(Some(PanelName::Deck), true, false));
        assert!(!owns_turn_sound(None, true, true), "卡组窗就绪");
        assert!(owns_turn_sound(None, true, false), "卡组窗没就绪时兜底");
        assert!(!owns_turn_sound(Some(PanelName::Opp), true, false));
        assert!(!owns_turn_sound(Some(PanelName::Bg), false, false));
    }

    #[test]
    fn chime_only_on_rising_edge_after_first_frame() {
        assert!(!turn_started(None, Some(true)), "首帧不响");
        assert!(turn_started(Some(false), Some(true)));
        assert!(!turn_started(Some(true), Some(true)));
        assert!(!turn_started(Some(true), Some(false)));
    }
}
