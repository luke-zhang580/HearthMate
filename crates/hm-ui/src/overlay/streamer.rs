//! O-07g 主播模式遮罩两片（TS `overlayHud.ts` 1745–1818 `positionMaskTile` / `renderStreamerMasks`）。
//!
//! - 主贴片 `#streamer-mask`：盖 VS 加载画面的对手名。默认档只在对局开始约 20 秒内显示，常驻档整局显示；
//! - 战棋贴片 `#streamer-mask-bg`：盖左侧排行榜名字浮窗，战棋对局内整局显示；
//! - 预览（局外 + `overlayPreview`）时两片都显示，便于拖拽定位。独立面板窗不画。
//!
//! 20 秒窗口的起点在宿主（`GameVM.streamerMaskUntil`，hm-core `StreamerMaskClock`）：这里只拿本机时钟与它比，
//! 窗口内挂**一只**到点计时器，到点重算一次显隐（TS `streamerMaskTimerDelay` 口径：剩余 + 250 ms，至少 250 ms），
//! 不再像 TS `noteStreamerGameFlow` 那样自己记起点。
//!
//! 位置是 0–1 屏幕比例（`overlayPosStreamerMask*`，O-12）：非法值（像素误入 > 1）整体回退默认并只告警一次，
//! `{-1,-1}` 是「用默认」；按客户区换算成像素、夹进视口（几何单源 `geometry::mask_tile_ratio` / `mask_tile_pixel`）。
//! 拖动中不回写、松手后到回显之前用已提交的比例（UI-04，w4-frame 的 `pointer_held` / `resolve_pending_ratio`）。
//! TS 每帧都重写一次位置；这里每帧也算，但与行内样式相同就不写（DOM 变更数 ≤ TS）。
//!
//! 文字与说明（`setTip`：`data-tip` + `title`）在第一次显示时才写上（TS 在可见分支里按语言指纹写），
//! 之后随语言更新；首次显示前两片是空节点，与 TS 首帧一致。

use std::cell::Cell;
use std::time::Duration;

use hm_contract::types::OverlayRatioPos;
use leptos::html::Div;
use leptos::prelude::*;

use super::ctx::use_overlay;
use super::drag::{bind_stage_drag, pointer_held, resolve_pending_ratio, StageKey};
use super::geometry::{mask_tile_pixel, mask_tile_ratio, Xy};
use super::layout::{use_viewport, Viewport};

/// 默认落位（屏幕比例，TS `STREAMER_MASK_DEF` / `STREAMER_MASK_BG_DEF`）。
const STREAMER_MASK_DEF: Xy = Xy { x: 0.72, y: 0.58 };
const STREAMER_MASK_BG_DEF: Xy = Xy { x: 0.035, y: 0.12 };
/// 夹进视口时右 / 下留的边（TS `maskTilePixel(…, 48)` / `(…, 24)`）。
const MARGIN_X: f64 = 48.0;
const MARGIN_Y: f64 = 24.0;
/// 到点计时的余量（TS `streamerMaskTimerDelay` 的 `pad`）。
const TIMER_PAD_MS: f64 = 250.0;

/// 显隐的全部输入（本帧事实；`now` 另给）。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct MaskInputs {
    /// 全屏层、悬浮层开着、主播模式开着
    enabled: bool,
    /// 局外且开着预览
    preview: bool,
    in_game: bool,
    /// 常驻档（整局显示）
    always: bool,
    /// 主贴片默认档的收起时刻（epoch ms，宿主墙钟）
    until: Option<i64>,
    /// 战棋对局（`AppState.bg` 有值）
    has_bg: bool,
}

/// 还在「对局开始约 20 秒」窗口内（TS `streamerMaskWithinWindow`，起点换成宿主给的收起时刻）。
fn within_window(until: Option<i64>, now_ms: f64) -> bool {
    until.is_some_and(|u| now_ms < u as f64)
}

/// 主贴片显隐（TS `streamerMaskMainVisible`）。
fn main_visible(i: &MaskInputs, now_ms: f64) -> bool {
    i.enabled && (i.preview || (i.in_game && (i.always || within_window(i.until, now_ms))))
}

/// 战棋贴片显隐（TS `streamerMaskBgVisible`）。
fn bg_visible(i: &MaskInputs) -> bool {
    i.enabled && (i.preview || (i.in_game && i.has_bg))
}

/// 到点重算的延迟（TS `streamerMaskTimerDelay`：`max(pad, 起点 + 窗口 − now + pad)`）。
fn timer_delay_ms(until: i64, now_ms: f64) -> f64 {
    (until as f64 - now_ms + TIMER_PAD_MS).max(TIMER_PAD_MS)
}

/// 比例坐标的三态（TS `ratioPosState`，O-12；与 `geometry::ratio_pos_state` 同口径，那份签名 §4.8 未定死，
/// 这里只用来分「合法 / 用默认 / 非法」三路）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RatioState {
    /// `{-1,-1}` 一类负值：用默认
    Default,
    /// 两轴都在 0–1
    Ratio,
    /// 像素值误入（> 1）
    Invalid,
}

fn ratio_state(pos: &OverlayRatioPos) -> RatioState {
    if pos.x < 0.0 || pos.y < 0.0 {
        RatioState::Default
    } else if pos.x <= 1.0 && pos.y <= 1.0 {
        RatioState::Ratio
    } else {
        RatioState::Invalid
    }
}

/// 一片遮罩此刻该落的客户区像素（TS `positionMaskTile` 的换算段）：非法 / 默认整体回退默认，不做单轴混用。
fn tile_pixels(pos: &OverlayRatioPos, def: Xy, vp: &Viewport) -> (f64, f64) {
    let usable = (ratio_state(pos) == RatioState::Ratio).then_some(pos);
    let r = mask_tile_ratio(usable, def);
    (
        mask_tile_pixel(r.x, vp.w, MARGIN_X),
        mask_tile_pixel(r.y, vp.h, MARGIN_Y),
    )
}

fn int_px(v: f64) -> String {
    // mask_tile_pixel 已取整（TS Math.round）：按整数写，不链接 Rust 浮点 Display（W-7）
    format!("{}px", v as i64)
}

thread_local! {
    /// 主贴片默认档的到点计时（同一时刻只有一只，TS `streamerMaskTimer`）
    static MASK_TIMER: Cell<Option<TimeoutHandle>> = const { Cell::new(None) };
}

fn clear_mask_timer() {
    if let Some(handle) = MASK_TIMER.take() {
        handle.clear();
    }
}

/// 把一片遮罩落到位（TS `positionMaskTile`）：拖动中整片不碰；松手后到回显之前用已提交的比例；
/// 非法比例只告警一次；与行内样式相同就不写。
fn position_tile(
    node: NodeRef<Div>,
    saved: OverlayRatioPos,
    def: Xy,
    vp: &Viewport,
    warned: &Cell<bool>,
) {
    let Some(el) = node.get_untracked() else {
        return;
    };
    if pointer_held(&el) {
        return;
    }
    let pos = resolve_pending_ratio(&el, saved);
    if ratio_state(&pos) == RatioState::Invalid && !warned.replace(true) {
        // 坐标经 serde_json 转串（不用 `{:?}`：那会链接 Rust 浮点格式化，W-7）
        leptos::logging::warn!(
            "[overlay] ratio position out of range (pixel value stored?): {} {}",
            el.id(),
            serde_json::to_string(&pos).unwrap_or_default()
        );
    }
    let (left, top) = tile_pixels(&pos, def, vp);
    let style = web_sys::HtmlElement::style(&el);
    for (prop, value) in [("left", int_px(left)), ("top", int_px(top))] {
        if style.get_property_value(prop).ok().as_deref() != Some(value.as_str()) {
            let _written = style.set_property(prop, &value);
        }
    }
}

fn mask_class(visible: bool, bg: bool) -> &'static str {
    match (visible, bg) {
        (true, false) => "panel streamer-mask",
        (false, false) => "panel streamer-mask hidden",
        (true, true) => "panel streamer-mask streamer-mask-bg",
        (false, true) => "panel streamer-mask streamer-mask-bg hidden",
    }
}

/// 主播遮罩两片（壳把它放在骨架里 `#calib-zones` 之后、`#deck-panel` 之前）。
#[component]
pub(crate) fn StreamerMasks() -> impl IntoView {
    let ctx = use_overlay();
    let tr = ctx.tr;
    let solo = ctx.solo.is_some();
    let viewport = use_viewport();
    let main_ref = NodeRef::<Div>::new();
    let bg_ref = NodeRef::<Div>::new();
    // 到点计时器触发一次 +1：显隐按本机时钟重算
    let tick = RwSignal::new(0_u32);

    let inputs = Memo::new(move |_| {
        let (in_game, until) = ctx.frame.game.with(|g| {
            g.as_ref()
                .map_or((false, None), |g| (g.in_game, g.streamer_mask_until))
        });
        let has_bg = ctx.frame.bg.with(Option::is_some);
        ctx.frame.settings.with(|s| {
            s.as_ref().map_or_else(MaskInputs::default, |s| MaskInputs {
                enabled: !solo && s.overlay_enabled && s.streamer_mode,
                preview: !in_game && s.overlay_preview,
                in_game,
                always: s.streamer_mask_always,
                until,
                has_bg,
            })
        })
    });
    let visible = Memo::new(move |_| {
        tick.track();
        let i = inputs.get();
        (main_visible(&i, js_sys::Date::now()), bg_visible(&i))
    });
    // 第一次显示之后才写文字与说明（见模块头）
    let ever_shown = Memo::new(move |prev: Option<&bool>| {
        prev.copied().unwrap_or(false) || {
            let (main, bg) = visible.get();
            main || bg
        }
    });

    // 默认档：窗口期内挂一只到期计时器，到点重算（render 自愈重挂，幂等）
    Effect::new(move |_| {
        let (show_main, _) = visible.get();
        let i = inputs.get();
        if !(show_main && i.in_game && !i.always) || MASK_TIMER.get().is_some() {
            return;
        }
        let Some(until) = i.until else {
            return;
        };
        let delay = timer_delay_ms(until, js_sys::Date::now());
        let armed = set_timeout_with_handle(
            move || {
                MASK_TIMER.set(None);
                tick.update(|n| *n = n.wrapping_add(1));
            },
            Duration::from_millis(delay as u64),
        );
        match armed {
            Ok(handle) => MASK_TIMER.set(Some(handle)),
            Err(err) => leptos::logging::warn!("[hm-ui] 主播遮罩计时失败：{err:?}"),
        }
    });
    on_cleanup(clear_mask_timer);

    // 落位：只给显示着的那片写；每帧都算（待回显超时要靠后续帧收敛，同 TS 每帧 render）
    let warned_main = Cell::new(false);
    let warned_bg = Cell::new(false);
    Effect::new(move |_| {
        ctx.frame.seq.track();
        let (show_main, show_bg) = visible.get();
        let vp = viewport.get();
        let positions = ctx.frame.settings.with(|s| {
            s.as_ref().map(|s| {
                (
                    s.overlay_pos_streamer_mask.clone(),
                    s.overlay_pos_streamer_mask_bg.clone(),
                )
            })
        });
        let Some((pos_main, pos_bg)) = positions else {
            return;
        };
        if show_main {
            position_tile(main_ref, pos_main, STREAMER_MASK_DEF, &vp, &warned_main);
        }
        if show_bg {
            position_tile(bg_ref, pos_bg, STREAMER_MASK_BG_DEF, &vp, &warned_bg);
        }
    });

    // 整片可拖（独立窗用标题栏拖整窗，不绑；TS bindDrag 对 soloPanel 早退）
    if !solo {
        bind_stage_drag(StageKey::StreamerMask, main_ref, main_ref);
        bind_stage_drag(StageKey::StreamerMaskBg, bg_ref, bg_ref);
    }

    let main_text = move || {
        if ever_shown.get() {
            tr.tracked()
                .text_or("overlay.yourOpponent", "Your Opponent")
        } else {
            String::new()
        }
    };
    let bg_text = move || {
        if ever_shown.get() {
            tr.get("overlay.opponent")
        } else {
            String::new()
        }
    };
    // TS setTip：空说明时 data-tip / title 都不写
    let tip = move || {
        ever_shown
            .get()
            .then(|| tr.tracked().text_or("overlay.streamerMaskTip", ""))
            .filter(|t| !t.is_empty())
    };
    view! {
        <div
            id="streamer-mask"
            node_ref=main_ref
            class=move || mask_class(visible.get().0, false)
            data-tip=tip
            title=tip
        >
            {main_text}
        </div>
        <div
            id="streamer-mask-bg"
            node_ref=bg_ref
            class=move || mask_class(visible.get().1, true)
            data-tip=tip
            title=tip
        >
            {bg_text}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs() -> MaskInputs {
        MaskInputs {
            enabled: true,
            ..MaskInputs::default()
        }
    }

    /// TS streamerMaskMainVisible / BgVisible 的真值表（主播模式关 / 独立窗时 enabled=false 一律不显示）。
    #[test]
    fn visibility_truth_table() {
        let now = 1_000_000.0;
        let off = MaskInputs::default();
        assert!(!main_visible(&off, now) && !bg_visible(&off));
        // 预览：两片都显示
        let preview = MaskInputs {
            preview: true,
            ..inputs()
        };
        assert!(main_visible(&preview, now) && bg_visible(&preview));
        // 局内默认档：窗口内显示、过点收起
        let fresh = MaskInputs {
            in_game: true,
            until: Some(1_015_000),
            ..inputs()
        };
        assert!(main_visible(&fresh, now));
        assert!(
            !main_visible(&fresh, 1_015_000.0),
            "到点即收（now < until 才在窗口内）"
        );
        // 宿主没给收起时刻（未知起点）：默认档不显示
        let unknown = MaskInputs {
            in_game: true,
            ..inputs()
        };
        assert!(!main_visible(&unknown, now));
        // 常驻档整局显示
        let always = MaskInputs {
            always: true,
            ..unknown
        };
        assert!(main_visible(&always, now + 1e9));
        // 战棋贴片：局内且战棋局
        assert!(!bg_visible(&unknown));
        assert!(bg_visible(&MaskInputs {
            has_bg: true,
            ..unknown
        }));
    }

    /// TS streamerMaskTimerDelay：剩余 + 250，至少 250。
    #[test]
    fn timer_delay_pads_and_floors() {
        assert_eq!(timer_delay_ms(1_020_000, 1_000_000.0), 20_250.0);
        assert_eq!(timer_delay_ms(1_000_000, 1_000_000.0), 250.0);
        assert_eq!(timer_delay_ms(999_000, 1_000_000.0), 250.0);
    }

    /// TS ratioPosState（O-12）：负值用默认、0–1 合法、> 1 非法。
    #[test]
    fn ratio_state_three_ways() {
        let p = |x, y| OverlayRatioPos { x, y };
        assert_eq!(ratio_state(&p(-1.0, -1.0)), RatioState::Default);
        assert_eq!(ratio_state(&p(-1.0, 0.5)), RatioState::Default);
        assert_eq!(ratio_state(&p(0.0, 1.0)), RatioState::Ratio);
        assert_eq!(ratio_state(&p(0.72, 0.58)), RatioState::Ratio);
        assert_eq!(ratio_state(&p(1385.0, 626.0)), RatioState::Invalid);
        assert_eq!(ratio_state(&p(0.5, 300.0)), RatioState::Invalid);
    }

    #[test]
    fn mask_classes_match_overlay_html() {
        assert_eq!(mask_class(false, false), "panel streamer-mask hidden");
        assert_eq!(
            mask_class(false, true),
            "panel streamer-mask streamer-mask-bg hidden"
        );
        assert_eq!(
            mask_class(true, true),
            "panel streamer-mask streamer-mask-bg"
        );
    }
}
