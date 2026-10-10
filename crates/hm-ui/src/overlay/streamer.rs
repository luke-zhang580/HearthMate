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

use super::ctx::{use_overlay, OverlayFrame};
use super::drag::{bind_stage_drag, pointer_held, resolve_pending_ratio, StageKey};
use super::geometry::{mask_tile_pixel, mask_tile_ratio, ratio_pos_state, RatioPosState, Xy};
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

/// 一片遮罩此刻该落的客户区像素（TS `positionMaskTile` 的换算段）：非法 / 默认整体回退默认，不做单轴混用。
fn tile_pixels(pos: &OverlayRatioPos, def: Xy, vp: &Viewport) -> (f64, f64) {
    let usable = (ratio_pos_state(Some(pos)) == RatioPosState::Ratio).then_some(pos);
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
    static MASK_TIMER: Cell<Option<crate::timers::Timer>> = const { Cell::new(None) };
}

fn clear_mask_timer() {
    if let Some(handle) = MASK_TIMER.take() {
        handle.clear();
    }
}

/// 到点计时器的代际键：(局内, 收起时刻)。离局（TS `clear`）或宿主换了收起时刻（对局中途关开主播模式、20 s 内连开
/// 两局）时，旧计时器作废（审计 a #113）。
type TimerKey = (bool, Option<i64>);

fn timer_key(i: &MaskInputs) -> TimerKey {
    (i.in_game, i.until)
}

/// 要不要有一只到点计时器：默认档主贴片显示中、局内、宿主给了收起时刻。
fn timer_wanted(show_main: bool, i: &MaskInputs) -> bool {
    show_main && i.in_game && !i.always && i.until.is_some()
}

/// 这一轮先清掉旧计时器：不再需要，或代际键变了。
fn timer_stale(prev: Option<TimerKey>, key: TimerKey, wanted: bool) -> bool {
    !wanted || prev.is_some_and(|p| p != key)
}

/// 计时 Effect 一轮的动作（纯函数）：`(先清旧计时器, 再挂一只新的)`。`armed` = 进来时已挂着一只。先按换代清旧
/// （[`timer_stale`]），清过或本来没挂、且仍需要时才挂——到点后计时器已自清（`armed = false`），同键仍需要就再挂一只
/// （审计 a #113 的自愈重挂；`tick` 驱动这一轮）。
fn timer_plan(prev: Option<TimerKey>, key: TimerKey, wanted: bool, armed: bool) -> (bool, bool) {
    let clear = timer_stale(prev, key, wanted);
    (clear, wanted && (clear || !armed))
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
    if ratio_pos_state(Some(&pos)) == RatioPosState::Invalid && !warned.replace(true) {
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

/// 遮罩落位 Effect 的早退键（ovl-early）：（显隐, 客户区与缩放, 两片位置, 拖拽纪元）。
type TileKey = (
    (bool, bool),
    Viewport,
    Option<(OverlayRatioPos, OverlayRatioPos)>,
    u64,
);

/// 遮罩落位 Effect 的一步：订阅照旧（`seq` + 显隐 / 客户区 / 设置，另读拖拽纪元），键变了才 `act`。
fn tile_step(
    prev: Option<TileKey>,
    frame: OverlayFrame,
    visible: Memo<(bool, bool)>,
    viewport: Memo<Viewport>,
    act: impl FnOnce(&TileKey),
) -> TileKey {
    crate::state::track_value(&frame.seq);
    let positions = frame.settings.with(|s| {
        s.as_ref().map(|s| {
            (
                s.overlay_pos_streamer_mask.clone(),
                s.overlay_pos_streamer_mask_bg.clone(),
            )
        })
    });
    let key = (
        visible.get(),
        viewport.get(),
        positions,
        super::drag::epoch(),
    );
    if prev.as_ref() != Some(&key) {
        act(&key);
    }
    key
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

    // 默认档：窗口期内挂一只到期计时器，到点重算。按 (局内, 收起时刻) 换代：键变了先清旧的再挂新的；到点后 `tick`
    // 直接驱动这里（显隐 Memo 没变时不通知），仍在窗口内就再挂一只——同 TS 每帧 render「显示中且没有计时器就重挂」
    Effect::new(move |prev: Option<TimerKey>| {
        tick.track();
        let (show_main, _) = visible.get();
        let i = inputs.get();
        let key = timer_key(&i);
        let wanted = timer_wanted(show_main, &i);
        let (clear, arm) = timer_plan(prev, key, wanted, MASK_TIMER.get().is_some());
        if clear {
            clear_mask_timer();
        }
        if !arm {
            return key;
        }
        let Some(until) = i.until else {
            return key;
        };
        let delay = timer_delay_ms(until, js_sys::Date::now());
        let armed = crate::timers::timeout(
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
        key
    });
    on_cleanup(clear_mask_timer);

    // 落位：只给显示着的那片写。TS 每帧 render 都算；这里按下面的键早退，待回显超时经拖拽纪元收敛
    let warned_main = Cell::new(false);
    let warned_bg = Cell::new(false);
    // ovl-early：显隐 / 客户区与缩放 / 两片位置 / 拖拽纪元（松手提交、待回显超时）都没变的帧不碰 DOM
    Effect::new(move |prev| {
        tile_step(
            prev,
            ctx.frame,
            visible,
            viewport,
            |(shown, vp, positions, _)| {
                let Some((pos_main, pos_bg)) = positions else {
                    return;
                };
                if shown.0 {
                    position_tile(
                        main_ref,
                        pos_main.clone(),
                        STREAMER_MASK_DEF,
                        vp,
                        &warned_main,
                    );
                }
                if shown.1 {
                    position_tile(bg_ref, pos_bg.clone(), STREAMER_MASK_BG_DEF, vp, &warned_bg);
                }
            },
        )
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

    /// 审计 a #113：到点计时按 (局内, 收起时刻) 换代——对局中途关开主播模式（宿主把收起时刻重置为 now + 20 s）、
    /// 20 s 内连开两局时旧计时器作废重挂；不再需要时清掉；同键且仍需要时保留。
    #[test]
    fn mask_timer_rekeys_on_game_or_deadline_change() {
        let shown = MaskInputs {
            in_game: true,
            until: Some(1_020_000),
            ..inputs()
        };
        assert!(timer_wanted(true, &shown));
        assert!(!timer_wanted(false, &shown), "主贴片没显示");
        assert!(!timer_wanted(
            true,
            &MaskInputs {
                always: true,
                ..shown
            }
        ));
        assert!(!timer_wanted(
            true,
            &MaskInputs {
                until: None,
                ..shown
            }
        ));
        let key = timer_key(&shown);
        assert_eq!(key, (true, Some(1_020_000)));
        assert!(!timer_stale(None, key, true), "首轮");
        assert!(!timer_stale(Some(key), key, true), "同键仍需要：保留");
        assert!(
            timer_stale(Some((true, Some(1_000_000))), key, true),
            "宿主重置了收起时刻"
        );
        assert!(
            timer_stale(Some((false, Some(1_020_000))), key, true),
            "离局后又进局"
        );
        assert!(timer_stale(Some(key), key, false), "不再需要");
    }

    /// 审计 a #113：计时 Effect 先按换代清旧计时器再挂；到点后（计时器已自清）同键仍需要就再挂一只自愈。
    #[test]
    fn mask_timer_plan_clears_before_rearming() {
        let key = (true, Some(1_020_000));
        let other = (true, Some(1_000_000));
        assert_eq!(
            timer_plan(None, key, true, false),
            (false, true),
            "首轮挂一只"
        );
        assert_eq!(
            timer_plan(Some(key), key, true, true),
            (false, false),
            "同键已挂着：不动"
        );
        assert_eq!(
            timer_plan(Some(key), key, true, false),
            (false, true),
            "到点自清后仍需要：再挂"
        );
        assert_eq!(
            timer_plan(Some(other), key, true, true),
            (true, true),
            "换代：先清旧再挂新"
        );
        assert_eq!(
            timer_plan(Some(key), key, false, true),
            (true, false),
            "不再需要：只清"
        );
        assert_eq!(timer_plan(None, key, false, false), (true, false));
    }

    /// TS ratioPosState（O-12）：负值用默认、0–1 合法、> 1 非法。
    #[test]
    fn ratio_state_three_ways() {
        let p = |x, y| OverlayRatioPos { x, y };
        let st = |x, y| ratio_pos_state(Some(&p(x, y)));
        assert_eq!(st(-1.0, -1.0), RatioPosState::Default);
        assert_eq!(st(-1.0, 0.5), RatioPosState::Default);
        assert_eq!(st(0.0, 1.0), RatioPosState::Ratio);
        assert_eq!(st(0.72, 0.58), RatioPosState::Ratio);
        assert_eq!(st(1385.0, 626.0), RatioPosState::Invalid);
        assert_eq!(st(0.5, 300.0), RatioPosState::Invalid);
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

    /// ovl-early：遮罩落位只换 seq 的同内容帧不碰 DOM；位置 / 显隐 / 客户区变了才落位。
    #[test]
    fn mask_tiles_skip_frames_with_unchanged_inputs() {
        use std::sync::atomic::{AtomicU32, Ordering};
        use std::sync::Arc;
        static PLACED: AtomicU32 = AtomicU32::new(0);
        let owner = Owner::new();
        owner.with(|| {
            let state: crate::state::FrameSignal<super::super::frame::OverlayState> =
                RwSignal::new(None);
            let frame = OverlayFrame::new(state);
            let shown = RwSignal::new((true, false));
            let visible = Memo::new(move |_| shown.get());
            let width = RwSignal::new(800.0);
            let viewport = Memo::new(move |_| Viewport {
                w: width.get(),
                h: 600.0,
                scale: 1.0,
                font_scale: 1.0,
            });
            let probe = Memo::new(move |prev: Option<&TileKey>| {
                tile_step(prev.cloned(), frame, visible, viewport, |_| {
                    PLACED.fetch_add(1, Ordering::Relaxed);
                })
            });
            let placed = || {
                probe.get();
                PLACED.load(Ordering::Relaxed)
            };
            let at = |seq: i64, x: f64| {
                let mut s = (*super::super::ctx::epoch_test_frame(seq, 5).expect("有帧")).clone();
                s.settings.overlay_pos_streamer_mask = OverlayRatioPos { x, y: 0.5 };
                Some(Arc::new(s))
            };
            assert_eq!(placed(), 1, "首跑");
            state.set(at(1, 0.25));
            assert_eq!(placed(), 2, "首帧：有了位置");
            state.set(at(2, 0.25));
            assert_eq!(placed(), 2, "只换 seq：不落位");
            state.set(at(3, 0.75));
            assert_eq!(placed(), 3, "位置变了：落位");
            shown.set((true, true));
            assert_eq!(placed(), 4, "显隐变了：落位");
            width.set(1024.0);
            assert_eq!(placed(), 5, "客户区变了：落位");
            state.set(at(4, 0.75));
            assert_eq!(placed(), 5, "又一帧同内容：不落位");
        });
    }
}
