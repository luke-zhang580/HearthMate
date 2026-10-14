//! 悬浮层几何纯函数（WASM-BRIEF-w4 §4.8；TS 来源 `src/shared/overlay/geometry.ts`）。
//!
//! 无 DOM、无 web-sys、无宿主调用：调用方负责把算出来的数写进 style / 窗口几何 IPC。
//! 单位（像素 / 比例 / vh）与 TS 相同；TS 的默认实参在 Rust 里写成显式实参，调用方照 TS 缺省传
//! （`margin` 60、`gap` 6、`min_h` 160、`fallback` 280、`base` 13、`min_w` 220 / `max_w` 420、`max_drop` 4、`slop` 2）。
//!
//! JS 语义对位：`Math.round` 是「半数向 +∞」（Rust `f64::round` 是向远离 0），统一走 [`js_round`]；
//! `Math.min` / `Math.max` 遇 NaN 得 NaN（Rust `f64::min` / `max` 吞掉 NaN），统一走 [`mn`] / [`mx`]。
//!
//! 不平移（宿主已下发结论 / 另有归属）：`oppHandMarkerCompact`（用 `OppHandMarkersVM.compact`）、`curveBarHeightPct` /
//! `curveBarLabel`（无调用方）、`SOLO_PANEL_NAMES` / `isSoloPanelName`（归 w4-shell `overlay/route.rs`）。

use hm_contract::types::{OverlayAnchor, OverlayAnchorEdge, OverlayPixelPos, OverlayRatioPos};

/* ───────────────────────── 通用类型与 JS 数值助手 ───────────────────────── */

#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Xy {
    pub x: f64,
    pub y: f64,
}

/// 屏上矩形（像素）：避让计算的公共形状（TS `OverlayScreenRect`）。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 舞台几何（TS `{ width, height, defaultX, defaultY }`）。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct StageRect {
    pub width: f64,
    pub height: f64,
    pub default_x: f64,
    pub default_y: f64,
}

/// 拖拽提交时记哪种锚点：列表面板贴边（`Edge`），舞台类相对居中缺省（`Center`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AnchorMode {
    Edge,
    Center,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PanelSide {
    Left,
    Right,
}

/// `Math.round`：半数向 +∞（`-2.5 → -2`），NaN / ±∞ 原样。
pub(crate) fn js_round(x: f64) -> f64 {
    let f = x.floor();
    if x - f >= 0.5 {
        f + 1.0
    } else {
        f
    }
}

/// `Math.max`：任一为 NaN 得 NaN。
fn mx(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b {
        a
    } else {
        b
    }
}

/// `Math.min`：任一为 NaN 得 NaN。
fn mn(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b {
        a
    } else {
        b
    }
}

fn clamp_range(v: f64, lo: f64, hi: f64) -> f64 {
    mx(lo, mn(hi, v))
}

/// 比例存五位小数：7680px 宽时误差 < 0.04px，读回四舍五入到整像素是稳定的。
const ANCHOR_PRECISION: f64 = 1e5;

fn round_ratio(v: f64) -> f64 {
    js_round(v * ANCHOR_PRECISION) / ANCHOR_PRECISION
}

/// 倍率入参：有限且 > 0 才用，否则按 1（TS `Number.isFinite(v) && v > 0 ? v : 1`）。
fn pos_or_one(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 {
        v
    } else {
        1.0
    }
}

/* ───────────────────────── 小函数 ───────────────────────── */

/// 徽章数量或宿主高度变了才重测固定高度缩放；纯数字刷新（场攻）不重测。入参 `(count, height)`。
pub(crate) fn counter_host_needs_refit(prev: (usize, f64), next: (usize, f64)) -> bool {
    prev.0 != next.0 || prev.1 != next.1
}

/* ───────────────────────── D-7：锚边 + 比例 ───────────────────────── */

/// 锚点只剩数值合法性（边已由类型解码保证）：`y` ∈ [0,1]；left / right 的 `x` ∈ [0,1]，center 的 `x` ∈ [-2,2]；
/// 非有限数一律非法。取值域与 hm-app `settings::sanitize_overlay_anchor` 相同。
pub(crate) fn valid_overlay_anchor(a: &OverlayAnchor) -> bool {
    if !a.x.is_finite() || !a.y.is_finite() || !(0.0..=1.0).contains(&a.y) {
        return false;
    }
    match a.h {
        OverlayAnchorEdge::Left | OverlayAnchorEdge::Right => (0.0..=1.0).contains(&a.x),
        OverlayAnchorEdge::Center => (-2.0..=2.0).contains(&a.x),
    }
}

/// 位置里带的锚点，合法才返回（TS `validOverlayAnchor(pos.anchor)`）。
fn valid_anchor_of(pos: &OverlayPixelPos) -> Option<&OverlayAnchor> {
    pos.anchor.as_ref().filter(|a| valid_overlay_anchor(a))
}

/// 像素落位 → 锚边 + 比例（D-7）。`width` 是屏上的实际宽（面板要乘缩放，舞台就是自身宽）。
///
/// - `Edge`：面板中线落在客户区哪一半就贴哪条边；`x` = 近边到该边的距离 ÷ 客户区宽；
/// - `Center`：`x` = 中线相对客户区中线的偏移 ÷ 客户区**高**；
/// - `y` 一律 = 上缘 ÷ 客户区高。
pub(crate) fn overlay_anchor_from_pixel(
    pos: Xy,
    width: f64,
    inner_w: f64,
    inner_h: f64,
    mode: AnchorMode,
) -> OverlayAnchor {
    let w_ = mx(1.0, inner_w);
    let h_ = mx(1.0, inner_h);
    let w = mx(0.0, width);
    let y = round_ratio(clamp_range(pos.y / h_, 0.0, 1.0));
    if mode == AnchorMode::Center {
        return OverlayAnchor {
            h: OverlayAnchorEdge::Center,
            x: round_ratio(clamp_range((pos.x + w / 2.0 - w_ / 2.0) / h_, -2.0, 2.0)),
            y,
        };
    }
    if pos.x + w / 2.0 >= w_ / 2.0 {
        return OverlayAnchor {
            h: OverlayAnchorEdge::Right,
            x: round_ratio(clamp_range((w_ - pos.x - w) / w_, 0.0, 1.0)),
            y,
        };
    }
    OverlayAnchor {
        h: OverlayAnchorEdge::Left,
        x: round_ratio(clamp_range(pos.x / w_, 0.0, 1.0)),
        y,
    }
}

/// 锚边 + 比例 → 当前客户区下的像素落位（整像素、未夹进视口，调用方按各自口径夹）。
pub(crate) fn overlay_pixel_from_anchor(
    a: &OverlayAnchor,
    width: f64,
    inner_w: f64,
    inner_h: f64,
) -> Xy {
    let w_ = mx(1.0, inner_w);
    let h_ = mx(1.0, inner_h);
    let w = mx(0.0, width);
    let x = match a.h {
        OverlayAnchorEdge::Left => a.x * w_,
        OverlayAnchorEdge::Right => w_ - a.x * w_ - w,
        OverlayAnchorEdge::Center => w_ / 2.0 - w / 2.0 + a.x * h_,
    };
    // 比例五位小数的舍入误差会让 0 附近算出 -0.001 之类，round 得到 -0；`+ 0.0` 归一成 +0
    Xy {
        x: js_round(x) + 0.0,
        y: js_round(a.y * h_) + 0.0,
    }
}

/// 面板本帧的落位输入（D-7）：有合法锚点就折算成像素（不小于 0——负数在 [`clamp_overlay_panel_pos`] 里
/// 是「用缺省」的哨兵），否则原样交回旧像素 / 哨兵。
pub(crate) fn resolve_overlay_panel_pos(
    pos: &OverlayPixelPos,
    width: f64,
    inner_w: f64,
    inner_h: f64,
) -> Xy {
    match valid_anchor_of(pos) {
        None => Xy { x: pos.x, y: pos.y },
        Some(a) => {
            let p = overlay_pixel_from_anchor(a, width, inner_w, inner_h);
            Xy {
                x: mx(0.0, p.x),
                y: mx(0.0, p.y),
            }
        }
    }
}

/// 旧版绝对像素位置的迁移（D-7）：返回要回写的值（原 `x` / `y` 原样留给旧构建 + 算出的锚点），不需要迁移时 `None`。
///
/// - 已有合法锚点、两轴都是哨兵（用缺省）、只有一轴是哨兵 → `None`；
/// - 旧值按**当前客户区**解读，先按渲染口径夹进视口（留 `margin` 可抓）再记锚点——迁移前后不跳。
pub(crate) fn migrate_overlay_pixel_pos(
    pos: Option<&OverlayPixelPos>,
    width: f64,
    inner_w: f64,
    inner_h: f64,
    mode: AnchorMode,
    margin: f64,
) -> Option<OverlayPixelPos> {
    let pos = pos?;
    if valid_anchor_of(pos).is_some() {
        return None;
    }
    if !pos.x.is_finite() || !pos.y.is_finite() || pos.x < 0.0 || pos.y < 0.0 {
        return None;
    }
    let shown = Xy {
        x: clamp_range(pos.x, 0.0, mx(0.0, inner_w - margin)),
        y: clamp_range(pos.y, 0.0, mx(0.0, inner_h - margin)),
    };
    Some(OverlayPixelPos {
        x: pos.x,
        y: pos.y,
        anchor: Some(overlay_anchor_from_pixel(
            shown, width, inner_w, inner_h, mode,
        )),
    })
}

/* ───────────────────────── UI-02 / UX-1：默认落位与避让带 ───────────────────────── */

/// 炉石核心牌桌区的横向跨度（左, 右）：任何宽高比下都按 4:3 居中、随客户区高缩放。
pub(crate) fn hs_board_span(inner_w: f64, inner_h: f64) -> (f64, f64) {
    let w = mx(1.0, inner_w);
    let half = (mx(1.0, inner_h) * 2.0) / 3.0;
    (mx(0.0, w / 2.0 - half), mn(w, w / 2.0 + half))
}

/// 避让区：结束回合按钮 / 出牌历史栏 / 双方英雄簇 / 对手手牌扇形。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AvoidZoneId {
    EndTurn,
    History,
    HeroMine,
    HeroOpp,
    OppHand,
}

/// 避让区矩形（客户区像素、整数；TS `OverlayAvoidZone`）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AvoidZone {
    pub id: AvoidZoneId,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// 游戏界面里悬浮层不该压住的地方（UI-02 / UX-1），顺序同 TS：endTurn / history / heroOpp / heroMine / oppHand。
///
/// 系数一律以**客户区高**为单位、相对 4:3 牌桌区取，数值是 1080p 画面的估值——**待真机校准**。
pub(crate) fn overlay_avoid_zones(inner_w: f64, inner_h: f64) -> Vec<AvoidZone> {
    let w_ = mx(1.0, inner_w);
    let h_ = mx(1.0, inner_h);
    let (board_left, board_right) = hs_board_span(w_, h_);
    let bx = |id: AvoidZoneId, x: f64, y: f64, w: f64, h: f64| {
        let x0 = mx(0.0, js_round(x));
        let x1 = mn(w_, js_round(x + w));
        AvoidZone {
            id,
            x: x0,
            y: js_round(y),
            w: mx(0.0, x1 - x0),
            h: js_round(h),
        }
    };
    vec![
        // 结束回合：牌桌右缘内侧、纵向正中偏上
        bx(
            AvoidZoneId::EndTurn,
            board_right - 0.17 * h_,
            0.4 * h_,
            0.15 * h_,
            0.14 * h_,
        ),
        // 出牌历史：贴牌桌左缘的一列，几乎通高
        bx(
            AvoidZoneId::History,
            board_left - 0.02 * h_,
            0.12 * h_,
            0.095 * h_,
            0.74 * h_,
        ),
        // 英雄簇（英雄 + 技能 + 武器）：水平居中，对手在上、我方在下
        bx(
            AvoidZoneId::HeroOpp,
            w_ / 2.0 - 0.18 * h_,
            0.07 * h_,
            0.36 * h_,
            0.23 * h_,
        ),
        bx(
            AvoidZoneId::HeroMine,
            w_ / 2.0 - 0.18 * h_,
            0.64 * h_,
            0.36 * h_,
            0.24 * h_,
        ),
        // 对手手牌扇形：顶边、略偏左
        bx(
            AvoidZoneId::OppHand,
            w_ / 2.0 - 0.25 * h_,
            0.0,
            0.42 * h_,
            0.12 * h_,
        ),
    ]
}

/// 面板离屏边的默认间距：0.6% 客户区高，至少 4px（1080p 上 6px）。
pub(crate) fn overlay_edge_gap(inner_h: f64) -> f64 {
    mx(4.0, js_round(mx(1.0, inner_h) * 0.006))
}

/// 我方面板贴边后压住结束回合按钮估算区的比例达到这一档，默认上缘就改到按钮下方（IR2-F-05）。
const END_TURN_YIELD_RATIO: f64 = 0.25;

/// 面板默认落位（UI-02 / IR2-F-05）：按客户区比例贴紧屏边，我方面板必要时整块让到结束回合按钮下方。
/// 我方（`Right`）贴右、对手 / 战棋 / 竞技场（`Left`）贴左；上缘 10% 客户区高。
pub(crate) fn overlay_default_panel_pos(
    side: PanelSide,
    width: f64,
    inner_w: f64,
    inner_h: f64,
) -> Xy {
    let w_ = mx(1.0, inner_w);
    let h_ = mx(1.0, inner_h);
    let gap = overlay_edge_gap(h_);
    let w = mx(0.0, width);
    let x = mx(
        0.0,
        js_round(if side == PanelSide::Right {
            w_ - gap - w
        } else {
            gap
        }),
    );
    let mut y = js_round(h_ * 0.1);
    if side == PanelSide::Right {
        let end_turn = overlay_avoid_zones(w_, h_)
            .into_iter()
            .find(|z| z.id == AvoidZoneId::EndTurn);
        if let Some(z) = end_turn.filter(|z| z.w > 0.0) {
            let covered = mx(0.0, mn(x + w, z.x + z.w) - mx(x, z.x));
            if covered >= END_TURN_YIELD_RATIO * z.w {
                y = z.y + z.h + gap;
            }
        }
    }
    Xy { x, y }
}

/// 面板上缘避让（IR2-F-04）：面板横向与任一矩形相交、且上缘在它底边之上时，把上缘压到它下方 `gap` 处。
/// 只用 `panel` 的 `x` / `y` / `w`（`h` 不用）。只往下挪，不改横向。
pub(crate) fn overlay_panel_top_avoiding(panel: Rect, rects: &[Rect], gap: f64) -> f64 {
    let mut y = panel.y;
    for r in rects {
        let x_overlap = mn(panel.x + panel.w, r.x + r.w) - mx(panel.x, r.x);
        if x_overlap <= 0.0 {
            continue;
        }
        if y < r.y + r.h {
            y = mx(y, (r.y + r.h + gap).ceil());
        }
    }
    y
}

/// 三选一 / 留牌舞台格内字号倍率（IR2-F-18）= 字号倍率 × 「悬浮层大小」，取三位小数。
/// TS 的 `undefined` 由调用方先取设置值；非有限 / ≤ 0 按 1。
pub(crate) fn overlay_stage_scale(font_scale: f64, user_scale: f64) -> f64 {
    js_round(pos_or_one(font_scale) * pos_or_one(user_scale) * 1000.0) / 1000.0
}

/// [`mulligan_stats_rects`] 入参（TS opts 逐字段）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MulliganRectsInput {
    pub inner_h: f64,
    pub stage_x: f64,
    pub stage_y: f64,
    pub count: usize,
    pub scale: f64,
}

/// 留牌评分格在屏上的估算矩形（IR2-F-04），与 overlay.css 的留牌舞台同一套 vh 公式。
/// 舞台落位 `stage_x` / `stage_y` 由调用方按 [`arena_draft_stage_pos`] 算好传入。
pub(crate) fn mulligan_stats_rects(i: &MulliganRectsInput) -> Vec<Rect> {
    let vh = mx(1.0, i.inner_h) / 100.0;
    let k = pos_or_one(i.scale);
    let n = if i.count >= 4 { 4 } else { i.count.max(1) };
    let nf = n as f64;
    let opt_left = (if n == 4 { 6.0 } else { 20.0 }) * vh;
    let opt_width = (if n == 4 { 128.0 } else { 100.0 }) * vh;
    let cell_w = opt_width / nf;
    let stats_w = mn(cell_w - 0.8 * vh, 22.0 * vh * k);
    let top = i.stage_y + 16.0 * vh;
    let badge = (1.05 * 1.3 * k + 0.3 + 0.4) * vh;
    let stats = (0.7 * 2.0 + 1.3 * k + 0.55 + 3.0425 * k + 0.15) * vh + 2.0;
    let h = (badge + stats + 0.6 * vh).ceil();
    (0..n)
        .map(|idx| {
            let cell_left = i.stage_x + opt_left + idx as f64 * cell_w;
            Rect {
                x: js_round(cell_left + (cell_w - stats_w) / 2.0),
                y: js_round(top),
                w: js_round(stats_w),
                h,
            }
        })
        .collect()
}

/// [`secret_cands_placement`] 入参（TS opts 逐字段）。`avoid` = 我方面板屏上矩形的左上角
/// （不在屏上时 `None`）；`gap` 缺省 4。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SecretCandsInput {
    pub inner_w: f64,
    pub inner_h: f64,
    pub font_scale: f64,
    pub user_scale: f64,
    pub avoid: Option<Xy>,
    pub gap: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SecretCandsPlacement {
    pub left: f64,
    pub width: f64,
    pub font_px: f64,
}

/// 奥秘候选浮窗落位（IR2-F-03）。缺省与 overlay.css 同口径：左缘 `50% + 24vh`、宽 19em、字号
/// `max(1.3vh × 字号倍率 × 悬浮层大小, 9px)`。我方面板挡在浮窗右侧时先缩宽（不窄于 13em），
/// 仍放不下再整体左移。
pub(crate) fn secret_cands_placement(i: &SecretCandsInput) -> SecretCandsPlacement {
    let w_ = mx(1.0, i.inner_w);
    let h_ = mx(1.0, i.inner_h);
    let font = pos_or_one(i.font_scale);
    let user = pos_or_one(i.user_scale);
    let font_px = mx((1.3 * h_ * font * user) / 100.0, 9.0);
    let gap = i.gap.unwrap_or(4.0);
    let mut left = w_ / 2.0 + 0.24 * h_;
    let mut width = 19.0 * font_px;
    // 浮窗底边：上缘 11vh + 最大高度 20vh（overlay.css）+ 内距与边
    let bottom = 0.31 * h_ + font_px;
    if let Some(a) = i.avoid {
        if a.x.is_finite() && a.y.is_finite() && a.y < bottom {
            let limit = a.x - gap;
            if a.x > left + gap && left + width > limit {
                width = mx(13.0 * font_px, limit - left);
                left = mn(left, limit - width);
            }
        }
    }
    // 左右缘各自取整再相减：分别取整宽与左缘会让右缘多出 1px、越过 gap
    let l = mx(0.0, js_round(left));
    let r = mx(l, js_round(left + width));
    SecretCandsPlacement {
        left: l,
        width: r - l,
        font_px: js_round(font_px * 100.0) / 100.0,
    }
}

/// overlay 面板坐标：负值走默认，夹进视口并留 `margin`（TS 缺省 60）边。
pub(crate) fn clamp_overlay_panel_pos(
    pos: Xy,
    def_x: f64,
    def_y: f64,
    inner_w: f64,
    inner_h: f64,
    margin: f64,
) -> Xy {
    Xy {
        x: mx(
            0.0,
            mn(if pos.x >= 0.0 { pos.x } else { def_x }, inner_w - margin),
        ),
        y: mx(
            0.0,
            mn(if pos.y >= 0.0 { pos.y } else { def_y }, inner_h - margin),
        ),
    }
}

/* ───────────────────────── UI-06：缩放与面板尺寸 ───────────────────────── */

/// UI-06：自动基准缩放的参照客户区高（1080p = 1）。
pub(crate) const OVERLAY_BASE_REF_H: f64 = 1080.0;

/// 自动基准缩放（UI-06）：面板随客户区高度等比缩放，夹在 0.8–2；坏输入回落 1。
pub(crate) fn overlay_base_scale(inner_h: f64) -> f64 {
    if !inner_h.is_finite() || inner_h <= 0.0 {
        return 1.0;
    }
    mx(0.8, mn(2.0, inner_h / OVERLAY_BASE_REF_H))
}

/// 面板实际缩放 = 自动基准 × 用户「悬浮层大小」，取三位小数（它进 `transform` 与缩放指纹）。
/// TS 的 `undefined` 由调用方先取设置值；非有限 / ≤ 0 按 1。
pub(crate) fn overlay_effective_scale(user_scale: f64, inner_h: f64) -> f64 {
    js_round(overlay_base_scale(inner_h) * pos_or_one(user_scale) * 1000.0) / 1000.0
}

/// 面板宽：`w > 0` 取 `w`，否则 `fallback`（TS 缺省 280）。
pub(crate) fn overlay_panel_width(w: f64, fallback: f64) -> f64 {
    if w > 0.0 {
        w
    } else {
        fallback
    }
}

/// 自动高度面板的上限（IR-F-08），单位是缩放前的像素。屏上占用 = 上限 × 缩放，须同时不超过客户区高的 82%、
/// 底边不越过客户区（留 [`overlay_edge_gap`]）；不低于 `min_h`（TS 缺省 160），贴底时宁可越界。
pub(crate) fn overlay_panel_auto_max_height(top: f64, inner_h: f64, scale: f64, min_h: f64) -> f64 {
    let h_ = mx(1.0, inner_h);
    let s = pos_or_one(scale);
    let screen = mn(0.82 * h_, h_ - mx(0.0, top) - overlay_edge_gap(h_));
    mx(min_h, (screen / s).floor())
}

/// 固定高度：不低于 `min_h`（TS 缺省 160），不超过视口剩余 / scale（`scale` 为 0 / NaN 按 1）。
pub(crate) fn overlay_panel_fixed_height(
    requested_h: f64,
    top: f64,
    inner_h: f64,
    scale: f64,
    min_h: f64,
) -> f64 {
    let s = if scale == 0.0 || scale.is_nan() {
        1.0
    } else {
        scale
    };
    let max_h = (inner_h - top) / s;
    mx(min_h, mn(requested_h, max_h))
}

/// [`overlay_panel_zoom_key`] 入参（TS opts 逐字段）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ZoomKeyInput<'a> {
    pub explicit_h: bool,
    pub font_scale: f64,
    pub overlay_scale: f64,
    pub width: &'a str,
    pub height: &'a str,
    pub inner_w: f64,
    pub inner_h: f64,
}

/// 正文 zoom 的去重键：`explicit|fontScale|overlayScale|width|height|innerWxinnerH`（TS 键的字段与顺序）。
/// 只拿来与上一次的键比相等（`layout::enqueue_zoom`），不上 DOM、不跟 TS 比串：四个浮点按位（`to_bits`）写成整数——
/// 不链 Rust 的 f64 格式化（W-7，同 `layout.rs` 的布局签名）。最短往返的 `Display` 本就与值一一对应，按位比相等与按串比
/// 只差在 NaN 载荷（不同载荷的 NaN 按位算变了，多重算一次缩放，无害）。
pub(crate) fn overlay_panel_zoom_key(i: &ZoomKeyInput<'_>) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}x{}",
        u8::from(i.explicit_h),
        i.font_scale.to_bits(),
        i.overlay_scale.to_bits(),
        i.width,
        i.height,
        i.inner_w.to_bits(),
        i.inner_h.to_bits()
    )
}

/* ───────────────────────── 遮罩贴片与舞台 ───────────────────────── */

/// 遮罩贴片：合法 0–1 比例用 pos，否则默认。
pub(crate) fn mask_tile_ratio(pos: Option<&OverlayRatioPos>, def: Xy) -> Xy {
    let xr = match pos {
        Some(p) if (0.0..=1.0).contains(&p.x) => p.x,
        _ => def.x,
    };
    let yr = match pos {
        Some(p) if (0.0..=1.0).contains(&p.y) => p.y,
        _ => def.y,
    };
    Xy { x: xr, y: yr }
}

pub(crate) fn mask_tile_pixel(ratio: f64, inner: f64, margin: f64) -> f64 {
    mx(0.0, mn(js_round(ratio * inner), inner - margin))
}

/// 竞技场三选一评分舞台的宽高比（Firestone 140vh × 100vh）。
const ARENA_DRAFT_STAGE_W_PER_H: f64 = 1.4;

/// 竞技场三选一评分舞台几何（P2-30）：永远是 1.4H × H，不被视口宽度夹取；默认位置水平居中（可为负）。
pub(crate) fn arena_draft_stage_rect(inner_w: f64, inner_h: f64) -> StageRect {
    let h = mx(1.0, inner_h);
    let w = mx(1.0, inner_w);
    let width = js_round(h * ARENA_DRAFT_STAGE_W_PER_H);
    StageRect {
        width,
        height: h,
        default_x: js_round((w - width) / 2.0),
        default_y: 0.0,
    }
}

/// 评分舞台落位（P2-30 / D-7）：带合法锚点按锚点折算（舞台类是 `Center`），夹进视口内至少留 `margin` 可抓；
/// 否则坐标 < 0 的哨兵走 `rect` 的居中默认值，用户拖过则夹进视口。三类舞台（三选一 / 留牌 / 对手手牌标记）共用。
pub(crate) fn arena_draft_stage_pos(
    pos: Option<&OverlayPixelPos>,
    rect: &StageRect,
    inner_w: f64,
    inner_h: f64,
    margin: f64,
) -> Xy {
    if let Some(a) = pos.and_then(valid_anchor_of) {
        let p = overlay_pixel_from_anchor(a, rect.width, inner_w, inner_h);
        return Xy {
            x: clamp_range(p.x, 0.0, inner_w - margin),
            y: clamp_range(p.y, 0.0, inner_h - margin),
        };
    }
    Xy {
        x: match pos {
            Some(p) if p.x >= 0.0 => mx(0.0, mn(p.x, inner_w - margin)),
            _ => rect.default_x,
        },
        y: match pos {
            Some(p) if p.y >= 0.0 => mx(0.0, mn(p.y, inner_h - margin)),
            _ => rect.default_y,
        },
    }
}

/* ───────────────────────── 对手手牌标记层（WP-2；Firestone opponent-card-infos 逐字口径） ───────────────────────── */

/// Firestone `opponent-card-infos` 扇形落位表（原始整数 × 0.2 → vh）。下标 `手牌数 - 1`（1–12），
/// 内层下标是手牌数组下标（0 起，已按 ZONE_POSITION 排好）。
const HAND_ARC_LEFT_RAW: [&[i32]; 12] = [
    &[-31],
    &[-58, -4],
    &[-75, -25, 23],
    &[-95, -52, -7, 39],
    &[-99, -65, -29, 6, 42],
    &[-103, -75, -45, -15, 17, 45],
    &[-106, -81, -56, -29, -3, 22, 46],
    &[-104, -84, -62, -40, -17, 6, 28, 48],
    &[-106, -87, -69, -49, -30, -10, 9, 29, 49],
    &[-108, -90, -74, -56, -39, -21, -3, 15, 33, 50],
    &[-109, -92, -76, -60, -44, -28, -13, 3, 20, 35, 50],
    &[-109, -95, -80, -66, -51, -37, -22, -7, 9, 23, 38, 53],
];

const HAND_ARC_TOP_RAW: [&[i32]; 12] = [
    &[29],
    &[28, 29],
    &[28, 28, 28],
    &[14, 24, 29, 25],
    &[15, 23, 30, 27, 21],
    &[10, 21, 27, 31, 29, 23],
    &[11, 21, 28, 31, 30, 26, 19],
    &[9, 19, 25, 29, 31, 30, 26, 19],
    &[3, 14, 23, 29, 31, 30, 28, 23, 15],
    &[5, 14, 21, 26, 31, 32, 31, 29, 23, 16],
    &[7, 15, 22, 28, 32, 34, 34, 32, 28, 23, 19],
    &[3, 11, 18, 25, 29, 32, 33, 33, 31, 28, 23, 18],
];

/// 原始整数 → vh 的换算系数（Firestone 逐字）。
const HAND_ARC_VH_SCALE: f64 = 0.2;

/// 落位表覆盖的最大手牌数；超出按比例映射回 12 张表。
pub(crate) const HAND_ARC_MAX_N: usize = 12;

/// 第 `index` 张对手手牌相对舞台中线的 vh 偏移 `(left_vh, top_vh)`（Firestone 同口径）。
/// `hand_size > 12` 按比例把下标映射回 12 张表；`hand_size == 0` 给中线保底点 `(0, 5.8)`，不 panic。
pub(crate) fn hand_arc_offset_vh(hand_size: usize, index: usize) -> (f64, f64) {
    if hand_size == 0 {
        return (0.0, 5.8);
    }
    let table_n = hand_size.clamp(1, HAND_ARC_MAX_N);
    let left_table = HAND_ARC_LEFT_RAW[table_n - 1];
    let top_table = HAND_ARC_TOP_RAW[table_n - 1];
    let mut i = index;
    if hand_size > HAND_ARC_MAX_N {
        let denom = (hand_size - 1).max(1) as f64;
        i = js_round(index as f64 / denom * (table_n - 1) as f64) as usize;
    }
    i = i.min(left_table.len() - 1);
    let round1 = |n: f64| js_round(n * 10.0) / 10.0;
    (
        round1(f64::from(left_table[i]) * HAND_ARC_VH_SCALE),
        round1(f64::from(top_table[i]) * HAND_ARC_VH_SCALE),
    )
}

/// 胶囊字号（像素，未乘 `--ohm-scale`）：舞台 `max(1.15vh × 字号倍率, 9px)`，胶囊 `max(0.95em, 9px / --ohm-scale)`。
pub(crate) fn opp_hand_marker_font_px(inner_h: f64, font_scale: f64, user_scale: f64) -> f64 {
    let font = pos_or_one(font_scale);
    let user = pos_or_one(user_scale);
    let stage = mx((1.15 * mx(1.0, inner_h) * font) / 100.0, 9.0);
    mx(0.95 * stage, 9.0 / user)
}

/// 一枚标记胶囊在舞台坐标系里的**屏上**矩形（像素，已乘 `--ohm-scale`）：`cx` 中心横坐标，`top` 上缘（未错排）。
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub(crate) struct OhmChipBox {
    pub cx: f64,
    pub top: f64,
    pub w: f64,
    pub h: f64,
}

/// 对手手牌标记的错排（IR2-F-02）：按胶囊实际宽高从左到右逐张排，与已排好的相交就往下错一排，返回每张下移的排数
/// （0 = 原位）。每排下移 `row_step` 像素；`max_drop`（TS 缺省 4）排都放不下时取压得最少、同样少取更靠后的一排。
pub(crate) fn opp_hand_marker_drops(
    boxes: &[OhmChipBox],
    row_step: f64,
    max_drop: u32,
) -> Vec<u32> {
    // (x0, x1, y0, y1)
    let mut placed: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(boxes.len());
    let mut out = Vec::with_capacity(boxes.len());
    let step = mx(1.0, row_step);
    for b in boxes {
        let at = |d: u32| {
            let y0 = b.top + f64::from(d) * step;
            (b.cx - b.w / 2.0, b.cx + b.w / 2.0, y0, y0 + b.h)
        };
        let mut best = 0;
        let mut best_cost = f64::INFINITY;
        for d in 0..=max_drop {
            let r = at(d);
            let mut cost = 0.0;
            for p in &placed {
                let ix = mn(r.1, p.1) - mx(r.0, p.0);
                let iy = mn(r.3, p.3) - mx(r.2, p.2);
                if ix > 0.0 && iy > 0.0 {
                    cost += ix * iy;
                }
            }
            // 排数用尽仍有交叠时取压得最少的一排；同样压得最少时取更靠后的一排（`<=`）
            if cost <= best_cost {
                best = d;
                best_cost = cost;
            }
            if cost == 0.0 {
                break;
            }
        }
        out.push(best);
        placed.push(at(best));
    }
    out
}

/// 对手手牌标记舞台的矩形（Firestone `opponent-hand-widget`）：宽 = min(W, H)、高 = 0.1×H、水平居中；
/// 缺省原点取窗口水平中线 `0.5(W−H)`（与 Firestone 的 0.53W 差额待真机校准，交给拖柄）。
pub(crate) fn hand_markers_stage_rect(inner_w: f64, inner_h: f64) -> StageRect {
    let h = mx(1.0, inner_h);
    let w = mx(1.0, inner_w);
    StageRect {
        width: mn(w, h),
        height: js_round(h * 0.1),
        default_x: mx(0.0, js_round(0.5 * (w - h))),
        default_y: 0.0,
    }
}

/* ───────────────────────── 内容高度与正文缩放 ───────────────────────── */

/// 字号像素：`round(base × scale)`（`base` TS 缺省 13；`scale` 的 `undefined` 由调用方先取 1）。
pub(crate) fn overlay_font_px(scale: f64, base: f64) -> f64 {
    js_round(base * scale)
}

/// 拉伸后的面板宽（TS 缺省 `min_w` 220 / `max_w` 420）。
pub(crate) fn overlay_resize_width(start_w: f64, dw: f64, min_w: f64, max_w: f64) -> f64 {
    mx(min_w, mn(start_w + dw, max_w))
}

/// 拖拽落点（TS 缺省 `margin` 60）。
pub(crate) fn overlay_drag_pos(
    client_x: f64,
    client_y: f64,
    dx: f64,
    dy: f64,
    inner_w: f64,
    inner_h: f64,
    margin: f64,
) -> Xy {
    Xy {
        x: mx(0.0, mn(client_x - dx, inner_w - margin)),
        y: mx(0.0, mn(client_y - dy, inner_h - margin)),
    }
}

/// 内容区自然高度（IR2-F-06）：**可见**子元素里最低的下缘 − 最高的上缘 + 上下内距。
/// 入参每项 `(top, height, visible)`；隐藏的不算；没有可见项得 0。
pub(crate) fn measure_visible_span(items: &[(f64, f64, bool)], pad: f64) -> f64 {
    let mut top = f64::INFINITY;
    let mut bottom = f64::NEG_INFINITY;
    for &(t, h, visible) in items {
        if !visible {
            continue;
        }
        top = mn(top, t);
        bottom = mx(bottom, t + h);
    }
    if !top.is_finite() || !bottom.is_finite() {
        return 0.0;
    }
    bottom - top + pad
}

/// 固定高度面板内容缩小的下限：再小字就读不清了，宁可滚动。
pub(crate) const BODY_ZOOM_FIT_MIN: f64 = 0.7;

/// 固定高度面板的内容缩放（IR2-F-06）：只缩不放；装得下 1；缩到 ≥0.7 能装下按比例；0.7 也装不下不缩（滚动）。
pub(crate) fn body_zoom_fit(avail: f64, natural: f64) -> f64 {
    if natural.is_nan() || natural <= 0.0 || avail.is_nan() || avail <= 0.0 || natural <= avail {
        return 1.0;
    }
    let z = avail / natural;
    if z >= BODY_ZOOM_FIT_MIN {
        js_round(z * 1000.0) / 1000.0
    } else {
        1.0
    }
}

/// 首轮缩放后的二次校正（[`body_zoom_fit`] 同口径）：上一轮不缩（1）就不校正；否则按实测高度等比修正，夹在 [0.7, 1]。
pub(crate) fn body_zoom_refit(z: f64, avail: f64, now: f64) -> f64 {
    if z >= 1.0 || now.is_nan() || now <= 0.0 || avail.is_nan() || avail <= 0.0 {
        return z;
    }
    mx(
        BODY_ZOOM_FIT_MIN,
        mn(1.0, js_round(((z * avail) / now) * 1000.0) / 1000.0),
    )
}

/// 实测高与可用高相差超过 `slop`（TS 缺省 2）才需要修正。
pub(crate) fn body_zoom_needs_fix(now: f64, avail: f64, slop: f64) -> bool {
    now > 0.0 && (now - avail).abs() > slop
}

/* ───────────────────────── 穿透白名单与命中矩形选择器 ───────────────────────── */

/// 可交互命中：面板内，或池浏览器挂在 `#card-pop` 上的控件；固定态提示条可点击关闭（O-10）。
/// `.secret-cands-list` 是贴屏奥秘浮窗里那层可滚动的候选列表；`.ohm-chips .ohm-chip` / `.ohm-handle` 同理——
/// 对手手牌标记层的舞台是横跨客户区上缘的透明带，只有胶囊本身与拖柄要能被点到，舞台宿主刻意**不挂 `.panel`**。
pub(crate) const OVERLAY_IGNORE_CLOSEST_SEL: &str = ".panel, .arena-draft-handle, .mulligan-handle, .ohm-handle, .secret-cands-list, .ohm-chips .ohm-chip, .mulligan-card-stats, .pop-gen-search, .pop-cost-chips, .pop-gen-pager, .pop-cost-chip, .pop-pin-hint, .pop-rel-card";

/// [`OVERLAY_IGNORE_CLOSEST_SEL`] 去掉三枚拖柄（锁定态的命中矩形选择器；由用例锁与上表同源）。
const OVERLAY_RECT_SEL_LOCKED: &str = ".panel, .secret-cands-list, .ohm-chips .ohm-chip, .mulligan-card-stats, .pop-gen-search, .pop-cost-chips, .pop-gen-pager, .pop-cost-chip, .pop-pin-hint, .pop-rel-card";

/// 悬浮层的悬停容器与它们的可命中块 `(container, hit)`（WP-3A · D1-02）。`hit` 必须在
/// [`OVERLAY_IGNORE_CLOSEST_SEL`] 里。TS 表里的 `reach` 全是 `'pointer'`（`'memory'` 预留未用），这里不带。
pub(crate) const OVERLAY_HOVER_CONTAINERS: &[(&str, &str)] = &[
    ("#deck-body", ".panel"),
    ("#opp-body", ".panel"),
    ("#mulligan-options", ".mulligan-card-stats"),
    ("#bg-body", ".panel"),
    ("#arena-draft-body", ".panel"),
    ("#opp-hand-markers", ".ohm-chips .ohm-chip"),
];

/// 三枚舞台拖柄（WP-3A · D-8）：只服务「校准落位」，锁定态淡出且**不上报命中矩形**。运行期用的是由它派生的
/// [`OVERLAY_RECT_SEL_LOCKED`]，这张表只给用例核对派生关系。
#[cfg(test)]
pub(crate) const OVERLAY_DRAG_HANDLE_SELS: &[&str] =
    &[".arena-draft-handle", ".mulligan-handle", ".ohm-handle"];

/// 命中矩形上报用的选择器（WP-3A · D-8）：未锁定 = 整张白名单；锁定 = 去掉拖柄。
pub(crate) fn overlay_rect_selector(locked: bool) -> &'static str {
    if locked {
        OVERLAY_RECT_SEL_LOCKED
    } else {
        OVERLAY_IGNORE_CLOSEST_SEL
    }
}

/// O-08：进度条改 `transform: scaleX`，填充比例 0–1（`pct` 0–100，非有限按 0）。
pub(crate) fn turn_progress_scale(pct: f64) -> f64 {
    let p = if pct.is_finite() { pct } else { 0.0 };
    mx(0.0, mn(1.0, p / 100.0))
}

/// O-22：穿透状态去重的记忆。`None` = 还没发过 / 还没见过。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub(crate) struct IgnoreSendMemo {
    pub last_sent: Option<bool>,
    pub last_locked: Option<bool>,
}

/// [`next_ignore_send`] 的结果（TS `{ send, value, memo }`）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct IgnoreSend {
    pub send: bool,
    pub value: bool,
    pub memo: IgnoreSendMemo,
}

/// O-22：`clickThroughLocked` 翻转时上次已发值失效，必须重发；否则只在最终值变化时发。
/// 形状照 TS `nextIgnoreSend(memo, locked, ignore)`（编排者给的 `now` 参数 TS 里没有，不加）。
pub(crate) fn next_ignore_send(memo: &IgnoreSendMemo, locked: bool, ignore: bool) -> IgnoreSend {
    let value = locked || ignore;
    let lock_flipped = memo.last_locked.is_some_and(|l| l != locked);
    let send = lock_flipped || memo.last_sent != Some(value);
    IgnoreSend {
        send,
        value,
        memo: IgnoreSendMemo {
            last_sent: if send { Some(value) } else { memo.last_sent },
            last_locked: Some(locked),
        },
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum RatioPosState {
    Default,
    Ratio,
    Invalid,
}

/// O-12：主播遮罩位置必须是 0–1 比例；像素值误入（> 1）报告非法。`{-1,-1}`（任一轴 < 0）是「用默认」哨兵。
pub(crate) fn ratio_pos_state(pos: Option<&OverlayRatioPos>) -> RatioPosState {
    let Some(p) = pos else {
        return RatioPosState::Default;
    };
    if p.x < 0.0 || p.y < 0.0 {
        return RatioPosState::Default;
    }
    if p.x <= 1.0 && p.y <= 1.0 {
        return RatioPosState::Ratio;
    }
    RatioPosState::Invalid
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 1e-9, "{a} != {b}");
    }

    fn near_xy(a: Xy, x: f64, y: f64) {
        assert!(
            (a.x - x).abs() < 1e-9 && (a.y - y).abs() < 1e-9,
            "{a:?} != ({x}, {y})"
        );
    }

    fn anchor(h: OverlayAnchorEdge, x: f64, y: f64) -> OverlayAnchor {
        OverlayAnchor { h, x, y }
    }

    fn near_anchor(a: &OverlayAnchor, h: OverlayAnchorEdge, x: f64, y: f64) {
        assert_eq!(a.h, h, "{a:?}");
        near(a.x, x);
        near(a.y, y);
    }

    fn pos(x: f64, y: f64) -> OverlayPixelPos {
        OverlayPixelPos { x, y, anchor: None }
    }

    fn zone(zs: &[AvoidZone], id: AvoidZoneId) -> AvoidZone {
        *zs.iter().find(|z| z.id == id).expect("zone")
    }

    fn selectors(s: &str) -> Vec<&str> {
        s.split(',').map(str::trim).collect()
    }

    /// 面板 [x, x+w] 与避让区的横向重叠（两者纵向都覆盖面板默认高度段，只比横向）
    fn overlap_x(x: f64, w: f64, z: &AvoidZone) -> f64 {
        mx(0.0, mn(x + w, z.x + z.w) - mx(x, z.x))
    }

    /* ── overlayPlacement.test.ts（16）的可平移部分 ── */

    // D-8：锁定态命中矩形选择器去掉三枚拖柄，其余照报；未锁定原样
    #[test]
    fn d8_locked_rect_selector_drops_the_three_drag_handles() {
        assert_eq!(overlay_rect_selector(false), OVERLAY_IGNORE_CLOSEST_SEL);
        let all = selectors(OVERLAY_IGNORE_CLOSEST_SEL);
        let locked = selectors(overlay_rect_selector(true));
        assert_eq!(OVERLAY_DRAG_HANDLE_SELS.len(), 3);
        for h in OVERLAY_DRAG_HANDLE_SELS {
            assert!(all.contains(h), "{h} 必须在白名单里（否则解锁态拖不动）");
            assert!(!locked.contains(h), "锁定态仍上报 {h}");
        }
        for keep in [".panel", ".secret-cands-list", ".ohm-chips .ohm-chip"] {
            assert!(locked.contains(&keep), "锁定态不该剔掉 {keep}");
        }
        assert_eq!(locked.len(), all.len() - OVERLAY_DRAG_HANDLE_SELS.len());
        // 常量 OVERLAY_RECT_SEL_LOCKED 与 TS 拼串（split / trim / filter / join(', ')）同源
        let derived: Vec<&str> = all
            .iter()
            .copied()
            .filter(|s| !s.is_empty() && !OVERLAY_DRAG_HANDLE_SELS.contains(s))
            .collect();
        assert_eq!(overlay_rect_selector(true), derived.join(", "));
    }

    // D1-02（选择器侧断言；overlay.html 含 id、overlay.css 放开 pointer-events 的两条归 w4-d2 探针）
    #[test]
    fn d1_02_hover_containers_hit_blocks_are_in_the_whitelist() {
        let white = selectors(OVERLAY_IGNORE_CLOSEST_SEL);
        assert!(OVERLAY_HOVER_CONTAINERS.len() >= 6, "扫描面非空");
        for (container, hit) in OVERLAY_HOVER_CONTAINERS {
            let id = container.strip_prefix('#').expect("以 # 开头");
            assert!(
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'),
                "{container}"
            );
            assert!(
                white.contains(hit),
                "{container} 的可命中块 {hit} 不在命中白名单里：光标压上去照样穿透"
            );
        }
        let mull = OVERLAY_HOVER_CONTAINERS
            .iter()
            .find(|(c, _)| *c == "#mulligan-options");
        assert_eq!(mull, Some(&("#mulligan-options", ".mulligan-card-stats")));
    }

    // UI-06：自动基准 = 客户区高 / 1080，夹 0.8–2；实际缩放再乘用户倍率
    #[test]
    fn ui06_base_scale_and_effective_scale() {
        near(overlay_base_scale(1080.0), 1.0);
        near(overlay_base_scale(2160.0), 2.0);
        near(overlay_base_scale(4320.0), 2.0);
        near(overlay_base_scale(720.0), 0.8);
        near(overlay_base_scale(1440.0), 4.0 / 3.0);
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            near(overlay_base_scale(bad), 1.0);
        }
        near(overlay_effective_scale(1.2, 1440.0), 1.6);
        near(overlay_effective_scale(1.0, 1080.0), 1.0);
        // TS undefined → 调用方先取设置值；这里用 NaN 代表「未设置」，按 1
        near(overlay_effective_scale(f64::NAN, 2160.0), 2.0);
        near(overlay_effective_scale(0.0, 1080.0), 1.0);
        // 三位小数：进 transform 与缩放指纹，不带浮点尾巴
        near(overlay_effective_scale(1.0, 1000.0), 0.926);
    }

    // IR-F-08：自动高度上限按上缘与缩放折算
    #[test]
    fn ir_f08_auto_max_height() {
        let gap = overlay_edge_gap(1080.0);
        for scale in [0.8, 1.0, 1.3, 1.6, 2.0] {
            for top in [0.0, 108.0, 300.0, 500.0, 800.0] {
                let max = overlay_panel_auto_max_height(top, 1080.0, scale, 160.0);
                assert!(max.fract() == 0.0, "上限带小数：{max}");
                assert!(
                    max * scale <= 0.82 * 1080.0 + 1e-6,
                    "s={scale} y={top}：超过 82vh"
                );
                if max > 160.0 {
                    assert!(
                        top + max * scale <= 1080.0 - gap,
                        "s={scale} y={top}：底栏越界"
                    );
                }
            }
        }
        near(
            overlay_panel_auto_max_height(108.0, 1080.0, 1.0, 160.0),
            885.0,
        );
        near(
            overlay_panel_auto_max_height(500.0, 1080.0, 1.3, 160.0),
            ((1080.0 - 500.0 - gap) / 1.3).floor(),
        );
        near(
            overlay_panel_auto_max_height(1020.0, 1080.0, 1.0, 160.0),
            160.0,
        );
        near(
            overlay_panel_auto_max_height(108.0, 1080.0, 0.0, 160.0),
            overlay_panel_auto_max_height(108.0, 1080.0, 1.0, 160.0),
        );
        near(
            overlay_panel_auto_max_height(108.0, 1080.0, f64::NAN, 160.0),
            overlay_panel_auto_max_height(108.0, 1080.0, 1.0, 160.0),
        );
    }

    // D-7：同一客户区里像素 → 锚点 → 像素逐像素还原（拖完松手不跳）
    #[test]
    fn d7_pixel_anchor_pixel_roundtrip() {
        for (w, h) in [
            (1920.0, 1080.0),
            (2560.0, 1440.0),
            (3840.0, 2160.0),
            (1280.0, 800.0),
            (1024.0, 768.0),
        ] {
            for x in [
                0.0,
                28.0,
                333.0,
                w / 2.0 - 140.0,
                w / 2.0 + 7.0,
                w - 308.0,
                w - 280.0,
            ] {
                for y in [0.0, 110.0, js_round(h * 0.47), h - 60.0] {
                    let p = Xy { x: js_round(x), y };
                    let a = overlay_anchor_from_pixel(p, 280.0, w, h, AnchorMode::Edge);
                    assert_eq!(
                        overlay_pixel_from_anchor(&a, 280.0, w, h),
                        p,
                        "{w}x{h} @{},{}",
                        p.x,
                        p.y
                    );
                    let c = overlay_anchor_from_pixel(p, 1512.0, w, h, AnchorMode::Center);
                    assert_eq!(
                        overlay_pixel_from_anchor(&c, 1512.0, w, h),
                        p,
                        "center {w}x{h}"
                    );
                }
            }
        }
    }

    // D-7：面板中线决定贴哪条边；x 是近边到该边的比例，y 是上缘 ÷ 客户区高
    #[test]
    fn d7_anchor_values() {
        let a = overlay_anchor_from_pixel(
            Xy {
                x: 1612.0,
                y: 110.0,
            },
            280.0,
            1920.0,
            1080.0,
            AnchorMode::Edge,
        );
        near_anchor(&a, OverlayAnchorEdge::Right, 0.01458, 0.10185);
        let a = overlay_anchor_from_pixel(
            Xy { x: 28.0, y: 110.0 },
            280.0,
            1920.0,
            1080.0,
            AnchorMode::Edge,
        );
        near_anchor(&a, OverlayAnchorEdge::Left, 0.01458, 0.10185);
        let a = overlay_anchor_from_pixel(
            Xy { x: 300.0, y: 0.0 },
            1512.0,
            1920.0,
            1080.0,
            AnchorMode::Center,
        );
        near_anchor(&a, OverlayAnchorEdge::Center, 0.08889, 0.0);
    }

    // D-7：换分辨率 / 宽高比后位置仍合理
    #[test]
    fn d7_resolution_change_keeps_edge_and_stage_offset() {
        let right = overlay_anchor_from_pixel(
            Xy {
                x: 1612.0,
                y: 110.0,
            },
            280.0,
            1920.0,
            1080.0,
            AnchorMode::Edge,
        );
        let at1440 = overlay_pixel_from_anchor(&right, 373.0, 2560.0, 1440.0);
        near(2560.0 - (at1440.x + 373.0), 37.0);
        near(at1440.y, 147.0);
        let ultra = overlay_pixel_from_anchor(&right, 280.0, 2560.0, 1080.0);
        near(2560.0 - (ultra.x + 280.0), 37.0);
        let narrow = overlay_pixel_from_anchor(&right, 224.0, 1280.0, 1024.0);
        assert!(narrow.x + 224.0 <= 1280.0, "跑出右缘：{}", narrow.x);

        // 三选一舞台：1080p 上右移 96px → 1440p 上右移 128px
        let stage1080 = arena_draft_stage_rect(1920.0, 1080.0);
        let center = overlay_anchor_from_pixel(
            Xy { x: 300.0, y: 0.0 },
            stage1080.width,
            1920.0,
            1080.0,
            AnchorMode::Center,
        );
        let stage1440 = arena_draft_stage_rect(2560.0, 1440.0);
        let with_anchor = |x: f64, y: f64, a: OverlayAnchor| OverlayPixelPos {
            x,
            y,
            anchor: Some(a),
        };
        let p = arena_draft_stage_pos(
            Some(&with_anchor(300.0, 0.0, center)),
            &stage1440,
            2560.0,
            1440.0,
            60.0,
        );
        near(p.x - stage1440.default_x, 128.0);
        // 对手手牌标记舞台同一口径（方形条，宽 = min(W, H)）
        let ohm = hand_markers_stage_rect(1920.0, 1080.0);
        let moved = overlay_anchor_from_pixel(
            Xy {
                x: ohm.default_x + 54.0,
                y: 10.0,
            },
            ohm.width,
            1920.0,
            1080.0,
            AnchorMode::Center,
        );
        let ohm1440 = hand_markers_stage_rect(2560.0, 1440.0);
        let q = arena_draft_stage_pos(
            Some(&with_anchor(0.0, 0.0, moved)),
            &ohm1440,
            2560.0,
            1440.0,
            60.0,
        );
        near(q.x - ohm1440.default_x, 72.0);
        near(q.y, 13.0);
    }

    // D-7：坏锚点不用；解析出的负坐标不会被当成「用缺省」的哨兵
    // （TS 里 null / 字符串 / 未知边 / 字符串数值等「形状错误」的坏值在 Rust 里由类型解码挡掉，此处只测数值域）
    #[test]
    fn d7_bad_anchors_and_resolve() {
        use OverlayAnchorEdge::{Center, Left, Right};
        for bad in [
            anchor(Left, 1.2, 0.1),
            anchor(Right, 0.1, -0.1),
            anchor(Center, 2.5, 0.0),
            anchor(Left, f64::NAN, 0.0),
            anchor(Left, 0.1, f64::NAN),
            anchor(Right, f64::INFINITY, 0.0),
        ] {
            assert!(!valid_overlay_anchor(&bad), "{bad:?}");
        }
        assert!(valid_overlay_anchor(&anchor(Center, -0.5, 0.2)));
        // 没有锚点：旧像素 / 哨兵原样交回
        near_xy(
            resolve_overlay_panel_pos(&pos(-1.0, -1.0), 280.0, 1920.0, 1080.0),
            -1.0,
            -1.0,
        );
        near_xy(
            resolve_overlay_panel_pos(&pos(40.0, 50.0), 280.0, 1920.0, 1080.0),
            40.0,
            50.0,
        );
        // 坏锚点同没有锚点
        let bad_pos = OverlayPixelPos {
            x: 7.0,
            y: 8.0,
            anchor: Some(anchor(Left, 1.2, 0.1)),
        };
        near_xy(
            resolve_overlay_panel_pos(&bad_pos, 280.0, 1920.0, 1080.0),
            7.0,
            8.0,
        );
        // 面板比贴右的空间还宽：折算出负数也夹到 0，不落回缺省位置
        let too_wide = OverlayPixelPos {
            x: 0.0,
            y: 0.0,
            anchor: Some(anchor(Right, 0.5, 0.1)),
        };
        near_xy(
            resolve_overlay_panel_pos(&too_wide, 700.0, 1000.0, 800.0),
            0.0,
            80.0,
        );
    }

    // D-7 迁移：旧像素按当前客户区解读、先夹进视口再记锚点，原 x / y 照留给旧构建
    #[test]
    fn d7_migrate_pixel_pos() {
        use OverlayAnchorEdge::{Center, Left, Right};
        let m = migrate_overlay_pixel_pos(
            Some(&pos(1600.0, 120.0)),
            280.0,
            1920.0,
            1080.0,
            AnchorMode::Edge,
            60.0,
        )
        .expect("迁移");
        near(m.x, 1600.0);
        near(m.y, 120.0);
        near_anchor(m.anchor.as_ref().expect("锚点"), Right, 0.02083, 0.11111);
        // 在更大的屏上存的、现在已跑出右下角：按此刻看到的（夹过的）位置记锚点
        let off = migrate_overlay_pixel_pos(
            Some(&pos(2400.0, 1300.0)),
            280.0,
            1920.0,
            1080.0,
            AnchorMode::Edge,
            60.0,
        )
        .expect("迁移");
        near(off.x, 2400.0);
        let a = off.anchor.expect("锚点");
        near_anchor(&a, Right, 0.0, 0.94444);
        near_xy(
            overlay_pixel_from_anchor(&a, 280.0, 1920.0, 1080.0),
            1640.0,
            1020.0,
        );
        // 不需要迁移：没有值 / 两轴哨兵 / 一轴哨兵 / 已有锚点
        assert_eq!(
            migrate_overlay_pixel_pos(None, 280.0, 1920.0, 1080.0, AnchorMode::Edge, 60.0),
            None
        );
        assert_eq!(
            migrate_overlay_pixel_pos(
                Some(&pos(-1.0, -1.0)),
                280.0,
                1920.0,
                1080.0,
                AnchorMode::Edge,
                60.0
            ),
            None
        );
        assert_eq!(
            migrate_overlay_pixel_pos(
                Some(&pos(300.0, -1.0)),
                280.0,
                1920.0,
                1080.0,
                AnchorMode::Edge,
                60.0
            ),
            None
        );
        let has = OverlayPixelPos {
            x: 300.0,
            y: 40.0,
            anchor: Some(anchor(Left, 0.15625, 0.03704)),
        };
        assert_eq!(
            migrate_overlay_pixel_pos(Some(&has), 280.0, 1920.0, 1080.0, AnchorMode::Edge, 60.0),
            None
        );
        // 舞台类按 center 口径迁移
        let stage = migrate_overlay_pixel_pos(
            Some(&pos(300.0, 0.0)),
            1512.0,
            1920.0,
            1080.0,
            AnchorMode::Center,
            60.0,
        )
        .expect("迁移");
        near_anchor(stage.anchor.as_ref().expect("锚点"), Center, 0.08889, 0.0);
    }

    // UX-1：避让区按 4:3 牌桌区与客户区高取，五块、落在客户区内
    #[test]
    fn ux1_avoid_zones() {
        assert_eq!(hs_board_span(1920.0, 1080.0), (240.0, 1680.0));
        assert_eq!(hs_board_span(1440.0, 1080.0), (0.0, 1440.0), "4:3 牌桌铺满");
        let zones = overlay_avoid_zones(1920.0, 1080.0);
        let ids: Vec<AvoidZoneId> = zones.iter().map(|z| z.id).collect();
        assert_eq!(
            ids,
            [
                AvoidZoneId::EndTurn,
                AvoidZoneId::History,
                AvoidZoneId::HeroOpp,
                AvoidZoneId::HeroMine,
                AvoidZoneId::OppHand
            ]
        );
        let e = zone(&zones, AvoidZoneId::EndTurn);
        assert_eq!((e.x, e.y, e.w, e.h), (1496.0, 432.0, 162.0, 151.0));
        let hi = zone(&zones, AvoidZoneId::History);
        assert_eq!((hi.x, hi.y, hi.w, hi.h), (218.0, 130.0, 103.0, 799.0));
        for (w, h) in [
            (1920.0, 1080.0),
            (1280.0, 800.0),
            (1024.0, 768.0),
            (3840.0, 1600.0),
        ] {
            for z in overlay_avoid_zones(w, h) {
                assert!(
                    z.x >= 0.0 && z.w >= 0.0 && z.x + z.w <= w,
                    "{w}x{h} {:?} 横向越界",
                    z.id
                );
                assert!(z.y >= 0.0 && z.y + z.h <= h, "{w}x{h} {:?} 纵向越界", z.id);
            }
        }
    }

    // UI-02：默认落位按客户区比例贴紧屏边
    #[test]
    fn ui02_default_panel_pos() {
        let (w, h) = (1920.0, 1080.0);
        near(overlay_edge_gap(1080.0), 6.0);
        near(overlay_edge_gap(480.0), 4.0);
        let deck = overlay_default_panel_pos(PanelSide::Right, 280.0, w, h);
        let opp = overlay_default_panel_pos(PanelSide::Left, 280.0, w, h);
        near_xy(deck, 1634.0, 108.0);
        near_xy(opp, 6.0, 108.0);
        let zones = overlay_avoid_zones(w, h);
        let end_turn = zone(&zones, AvoidZoneId::EndTurn);
        let history = zone(&zones, AvoidZoneId::History);
        // 旧版固定 28 / 110：我方左缘 1612、对手 28..308
        near(overlap_x(1612.0, 280.0, &end_turn), 46.0);
        near(overlap_x(deck.x, 280.0, &end_turn), 24.0);
        near(overlap_x(28.0, 280.0, &history), 90.0);
        near(overlap_x(opp.x, 280.0, &history), 68.0);
        // 21:9：屏边留白放得下面板，一点不压
        let ultra = overlay_avoid_zones(2560.0, 1080.0);
        let wide_deck = overlay_default_panel_pos(PanelSide::Right, 280.0, 2560.0, 1080.0);
        let wide_opp = overlay_default_panel_pos(PanelSide::Left, 280.0, 2560.0, 1080.0);
        near(
            overlap_x(wide_deck.x, 280.0, &zone(&ultra, AvoidZoneId::EndTurn)),
            0.0,
        );
        near(
            overlap_x(wide_opp.x, 280.0, &zone(&ultra, AvoidZoneId::History)),
            0.0,
        );
        // 4K（自动基准 2 → 屏上宽 560）：仍贴右，上缘 10%
        near_xy(
            overlay_default_panel_pos(PanelSide::Right, 560.0, 3840.0, 2160.0),
            3267.0,
            216.0,
        );
        // 面板比屏还宽：不给负坐标（负数是「用缺省」的哨兵）
        near(
            overlay_default_panel_pos(PanelSide::Right, 900.0, 800.0, 600.0).x,
            0.0,
        );
    }

    // UX-1（选择器侧）：校准层不进命中白名单（其余 CSS / HTML 断言归 w4-tools 的 D2 探针）
    #[test]
    fn ux1_calib_not_in_whitelist() {
        assert!(!OVERLAY_IGNORE_CLOSEST_SEL.contains("calib"));
    }

    /* ── overlayR7Units.test.ts 几何部分（IR2-F-03 / 04 / 05 / 06 / 18） ── */

    fn secret_in(w: f64, h: f64, font: f64, user: f64, avoid: Option<Xy>) -> SecretCandsPlacement {
        secret_cands_placement(&SecretCandsInput {
            inner_w: w,
            inner_h: h,
            font_scale: font,
            user_scale: user,
            avoid,
            gap: None,
        })
    }

    // IR2-F-03：奥秘浮窗与我方面板互避
    #[test]
    fn ir2_f03_secret_cands_avoid_panel() {
        for (w, h, user) in [
            (1920.0, 1080.0, 1.6),
            (1280.0, 800.0, 1.6),
            (1366.0, 768.0, 1.4),
            (1024.0, 768.0, 1.0),
        ] {
            let deck_w = 280.0 * overlay_effective_scale(user, h);
            let deck = Xy {
                x: js_round(w - overlay_edge_gap(h) - deck_w),
                y: js_round(h * 0.1),
            };
            let before = secret_in(w, h, 1.0, user, None);
            assert!(
                before.left + before.width > deck.x,
                "{w}x{h} s{user}：前置——缺省浮窗右缘应压住面板左缘 {}",
                deck.x
            );
            let p = secret_in(w, h, 1.0, user, Some(deck));
            assert!(
                p.left + p.width <= deck.x - 4.0,
                "{w}x{h} s{user}：浮窗右缘 {} 越过面板左缘 {} − 4",
                p.left + p.width,
                deck.x
            );
            assert!(
                p.width >= (13.0 * p.font_px).floor() - 1.0,
                "{w}x{h} s{user}：浮窗被压得太窄"
            );
            assert!(p.left >= 0.0);
        }
        // 面板整块在浮窗下方或被拖到浮窗左侧：照缺省
        let plain = secret_in(1280.0, 800.0, 1.0, 1.0, None);
        assert_eq!(
            secret_in(
                1280.0,
                800.0,
                1.0,
                1.0,
                Some(Xy {
                    x: 1051.0,
                    y: 437.0
                })
            ),
            plain
        );
        assert_eq!(
            secret_in(1280.0, 800.0, 1.0, 1.0, Some(Xy { x: 5.0, y: 80.0 })),
            plain
        );
        // 缺省与 overlay.css 同口径：左缘 50% + 24vh、宽 19em、字号 1.3vh
        let hd = secret_in(1920.0, 1080.0, 1.0, 1.0, None);
        near(hd.left, 1219.0);
        near(hd.width, 267.0);
    }

    // IR2-F-04：留牌评分格压住面板时面板上缘让到评分格下方
    #[test]
    fn ir2_f04_mulligan_rects_and_top_avoiding() {
        let rects_for = |w: f64, h: f64, scale: f64, count: usize| {
            let stage = arena_draft_stage_pos(None, &arena_draft_stage_rect(w, h), w, h, 60.0);
            mulligan_stats_rects(&MulliganRectsInput {
                inner_h: h,
                stage_x: stage.x,
                stage_y: stage.y,
                count,
                scale,
            })
        };
        for (w, h, user) in [
            (1280.0, 800.0, 1.0),
            (1024.0, 768.0, 1.0),
            (1920.0, 1080.0, 1.4),
            (1366.0, 768.0, 1.0),
        ] {
            let rects = rects_for(w, h, overlay_stage_scale(1.0, user), 4);
            assert_eq!(rects.len(), 4);
            let pw = 280.0 * overlay_effective_scale(user, h);
            for side in [PanelSide::Left, PanelSide::Right] {
                let def = overlay_default_panel_pos(side, pw, w, h);
                let y = overlay_panel_top_avoiding(
                    Rect {
                        x: def.x,
                        y: def.y,
                        w: pw,
                        h: 0.0,
                    },
                    &rects,
                    6.0,
                );
                for r in &rects {
                    let x_overlap = mn(def.x + pw, r.x + r.w) - mx(def.x, r.x);
                    if x_overlap > 0.0 {
                        assert!(
                            y >= r.y + r.h,
                            "{w}x{h} s{user} {side:?}：面板上缘 {y} 仍压评分格（格底 {}）",
                            r.y + r.h
                        );
                    }
                }
            }
        }
        // 前置（修前实测 hits x61）：1280×800 缺省对手面板横向压住最左一格 61px、上缘在格底之上
        let r800 = rects_for(1280.0, 800.0, 1.0, 4);
        let opp = overlay_default_panel_pos(PanelSide::Left, 224.0, 1280.0, 800.0);
        near(
            mn(opp.x + 224.0, r800[0].x + r800[0].w) - mx(opp.x, r800[0].x),
            61.0,
        );
        assert!(opp.y < r800[0].y + r800[0].h);
        // 3 张（先手）时选项区在中间 100vh：1280×800 两侧面板都不压
        let three = rects_for(1280.0, 800.0, 1.0, 3);
        near(
            overlay_panel_top_avoiding(
                Rect {
                    x: opp.x,
                    y: opp.y,
                    w: 224.0,
                    h: 0.0,
                },
                &three,
                6.0,
            ),
            opp.y,
        );
        // 评分格宽随格内字号倍率放大（IR2-F-18），列宽封顶
        let at = |scale: f64| {
            mulligan_stats_rects(&MulliganRectsInput {
                inner_h: 1080.0,
                stage_x: 0.0,
                stage_y: 0.0,
                count: 4,
                scale,
            })
        };
        let (k14, k10) = (at(1.4), at(1.0));
        assert!(k14[0].w > k10[0].w && k14[0].h > k10[0].h);
        assert!(k14[0].w <= (128.0 * 10.8) / 4.0);
    }

    // IR2-F-05：16:10 / 4:3 / 1366×768 上我方面板缺省落位让到结束回合下方
    #[test]
    fn ir2_f05_default_pos_yields_to_end_turn() {
        for (w, h) in [
            (1280.0, 800.0),
            (1366.0, 768.0),
            (1024.0, 768.0),
            (1440.0, 900.0),
            (1920.0, 1200.0),
        ] {
            let pw = 280.0 * overlay_effective_scale(1.0, h);
            let def = overlay_default_panel_pos(PanelSide::Right, pw, w, h);
            let end_turn = zone(&overlay_avoid_zones(w, h), AvoidZoneId::EndTurn);
            assert!(
                overlap_x(def.x, pw, &end_turn) > 0.0,
                "{w}x{h}：前置——贴边面板横向确实压着结束回合区"
            );
            assert!(
                def.y >= end_turn.y + end_turn.h,
                "{w}x{h}：我方面板上缘 {} 仍压结束回合区",
                def.y
            );
            assert!(
                def.y <= h - 160.0,
                "{w}x{h}：让位后面板只剩 {}px",
                h - def.y
            );
        }
        near_xy(
            overlay_default_panel_pos(PanelSide::Right, 280.0, 1920.0, 1080.0),
            1634.0,
            108.0,
        );
        near(
            overlay_default_panel_pos(PanelSide::Right, 280.0, 2560.0, 1080.0).y,
            108.0,
        );
        near(
            overlay_default_panel_pos(PanelSide::Left, 224.0, 1280.0, 800.0).y,
            80.0,
        );
    }

    // IR2-F-06：内容高只量可见子元素；固定高度面板只缩不放
    #[test]
    fn ir2_f06_visible_span_and_body_zoom() {
        near(
            measure_visible_span(&[(8.0, 200.0, true), (0.0, 0.0, false)], 8.0),
            208.0,
        );
        near(
            measure_visible_span(&[(300.0, 30.0, true), (4.0, 40.0, true)], 8.0),
            334.0,
        );
        near(measure_visible_span(&[(0.0, 0.0, false)], 8.0), 0.0);
        near(body_zoom_fit(433.0, 200.0), 1.0);
        near(body_zoom_fit(433.0, 500.0), 0.866);
        near(body_zoom_fit(525.0, 848.0), 1.0);
        near(body_zoom_fit(0.0, 100.0), 1.0);
        near(body_zoom_refit(1.0, 400.0, 500.0), 1.0);
        near(body_zoom_refit(0.8, 400.0, 420.0), 0.762);
        near(body_zoom_refit(0.75, 400.0, 300.0), 1.0);
        near(body_zoom_refit(0.72, 400.0, 500.0), 0.7);
    }

    // IR2-F-18：舞台格内字号倍率 = 字号 × 悬浮层大小（坏值按 1）
    #[test]
    fn ir2_f18_stage_scale() {
        near(overlay_stage_scale(1.0, 1.4), 1.4);
        near(overlay_stage_scale(1.15, 1.2), 1.38);
        near(overlay_stage_scale(f64::NAN, f64::NAN), 1.0);
        near(overlay_stage_scale(0.0, f64::NAN), 1.0);
    }

    /* ── 新增（TS 无对应用例的函数，防平移手误） ── */

    #[test]
    fn js_round_is_half_toward_positive_infinity() {
        near(js_round(2.5), 3.0);
        near(js_round(-2.5), -2.0);
        near(js_round(-0.4), 0.0);
        near(js_round(0.49999999999999994), 0.0);
        assert!(js_round(f64::NAN).is_nan());
        // -0 归一：round(-0.3) 在 JS 是 -0，pixel_from_anchor 再 + 0.0 归成 +0
        assert!((js_round(-0.3) + 0.0).is_sign_positive());
    }

    #[test]
    fn small_helpers() {
        assert!(counter_host_needs_refit((3, 40.0), (4, 40.0)));
        assert!(counter_host_needs_refit((3, 40.0), (3, 41.0)));
        assert!(!counter_host_needs_refit((3, 40.0), (3, 40.0)));
        near(overlay_panel_width(0.0, 280.0), 280.0);
        near(overlay_panel_width(300.0, 280.0), 300.0);
        near(
            overlay_panel_fixed_height(2000.0, 100.0, 1000.0, 2.0, 160.0),
            450.0,
        );
        near(
            overlay_panel_fixed_height(50.0, 100.0, 1000.0, 0.0, 160.0),
            160.0,
        );
        near(overlay_font_px(1.2, 13.0), 16.0);
        near(overlay_resize_width(300.0, 500.0, 220.0, 420.0), 420.0);
        near(overlay_resize_width(300.0, -500.0, 220.0, 420.0), 220.0);
        near_xy(
            overlay_drag_pos(500.0, 400.0, 20.0, 10.0, 1920.0, 1080.0, 60.0),
            480.0,
            390.0,
        );
        near_xy(
            overlay_drag_pos(5000.0, -9.0, 0.0, 0.0, 1920.0, 1080.0, 60.0),
            1860.0,
            0.0,
        );
        near_xy(
            clamp_overlay_panel_pos(Xy { x: -1.0, y: 5000.0 }, 40.0, 50.0, 1920.0, 1080.0, 60.0),
            40.0,
            1020.0,
        );
        assert!(body_zoom_needs_fix(100.0, 110.0, 2.0));
        assert!(!body_zoom_needs_fix(100.0, 101.0, 2.0));
        assert!(!body_zoom_needs_fix(0.0, 110.0, 2.0));
        near(turn_progress_scale(50.0), 0.5);
        near(turn_progress_scale(250.0), 1.0);
        near(turn_progress_scale(f64::NAN), 0.0);
        near(mask_tile_pixel(0.5, 1920.0, 60.0), 960.0);
        near(mask_tile_pixel(1.0, 1920.0, 60.0), 1860.0);
    }

    #[test]
    fn mask_tile_ratio_and_ratio_pos_state() {
        let def = Xy { x: 0.1, y: 0.2 };
        near_xy(mask_tile_ratio(None, def), 0.1, 0.2);
        near_xy(
            mask_tile_ratio(Some(&OverlayRatioPos { x: 0.5, y: 2.0 }), def),
            0.5,
            0.2,
        );
        near_xy(
            mask_tile_ratio(Some(&OverlayRatioPos { x: -1.0, y: -1.0 }), def),
            0.1,
            0.2,
        );
        assert_eq!(ratio_pos_state(None), RatioPosState::Default);
        assert_eq!(
            ratio_pos_state(Some(&OverlayRatioPos { x: -1.0, y: -1.0 })),
            RatioPosState::Default
        );
        assert_eq!(
            ratio_pos_state(Some(&OverlayRatioPos { x: 0.3, y: 1.0 })),
            RatioPosState::Ratio
        );
        assert_eq!(
            ratio_pos_state(Some(&OverlayRatioPos { x: 300.0, y: 0.5 })),
            RatioPosState::Invalid
        );
    }

    #[test]
    fn stage_rects_and_stage_pos_without_anchor() {
        let r = arena_draft_stage_rect(1920.0, 1080.0);
        assert_eq!(
            r,
            StageRect {
                width: 1512.0,
                height: 1080.0,
                default_x: 204.0,
                default_y: 0.0
            }
        );
        // 窄屏：宽度不被视口夹取，默认位置可为负
        near(arena_draft_stage_rect(800.0, 1080.0).default_x, -356.0);
        let o = hand_markers_stage_rect(1920.0, 1080.0);
        assert_eq!(
            o,
            StageRect {
                width: 1080.0,
                height: 108.0,
                default_x: 420.0,
                default_y: 0.0
            }
        );
        // 哨兵走默认；拖过的夹进视口留 60px
        near_xy(
            arena_draft_stage_pos(None, &r, 1920.0, 1080.0, 60.0),
            204.0,
            0.0,
        );
        near_xy(
            arena_draft_stage_pos(Some(&pos(-1.0, -1.0)), &r, 1920.0, 1080.0, 60.0),
            204.0,
            0.0,
        );
        near_xy(
            arena_draft_stage_pos(Some(&pos(5000.0, 40.0)), &r, 1920.0, 1080.0, 60.0),
            1860.0,
            40.0,
        );
    }

    #[test]
    fn hand_arc_table_and_overflow() {
        assert_eq!(hand_arc_offset_vh(1, 0), (-6.2, 5.8));
        assert_eq!(hand_arc_offset_vh(0, 0), (0.0, 5.8));
        // 下标越界按末项
        assert_eq!(hand_arc_offset_vh(2, 9), hand_arc_offset_vh(2, 1));
        let (l, t) = hand_arc_offset_vh(10, 0);
        near(l, -21.6);
        near(t, 1.0);
        // 爆手牌：两端仍贴着 12 张表的两端
        assert_eq!(hand_arc_offset_vh(20, 0), hand_arc_offset_vh(12, 0));
        assert_eq!(hand_arc_offset_vh(20, 19), hand_arc_offset_vh(12, 11));
        for n in 1..=HAND_ARC_MAX_N {
            assert_eq!(HAND_ARC_LEFT_RAW[n - 1].len(), n);
            assert_eq!(HAND_ARC_TOP_RAW[n - 1].len(), n);
        }
    }

    #[test]
    fn opp_hand_marker_font_and_drops() {
        near(opp_hand_marker_font_px(1080.0, 1.0, 1.0), 0.95 * 12.42);
        near(opp_hand_marker_font_px(300.0, 1.0, 0.5), 18.0);
        let b = |cx: f64| OhmChipBox {
            cx,
            top: 0.0,
            w: 100.0,
            h: 20.0,
        };
        // 互不相交：原位
        assert_eq!(opp_hand_marker_drops(&[b(0.0), b(200.0)], 24.0, 4), [0, 0]);
        // 第二枚压住第一枚：错一排
        assert_eq!(opp_hand_marker_drops(&[b(0.0), b(40.0)], 24.0, 4), [0, 1]);
        // 排数用尽：取压得最少且更靠后的一排
        assert_eq!(opp_hand_marker_drops(&[b(0.0), b(0.0)], 10.0, 1), [0, 1]);
        assert_eq!(opp_hand_marker_drops(&[], 24.0, 4), Vec::<u32>::new());
    }

    #[test]
    fn ignore_send_dedup() {
        let m0 = IgnoreSendMemo::default();
        let a = next_ignore_send(&m0, false, true);
        assert!(a.send && a.value);
        assert_eq!(
            a.memo,
            IgnoreSendMemo {
                last_sent: Some(true),
                last_locked: Some(false)
            }
        );
        // 值没变不再发
        let b = next_ignore_send(&a.memo, false, true);
        assert!(!b.send);
        assert_eq!(b.memo, a.memo);
        // 锁定翻转：即使最终值相同也必须重发
        let c = next_ignore_send(&b.memo, true, true);
        assert!(c.send && c.value);
        // 锁定时恒穿透
        let d = next_ignore_send(&c.memo, true, false);
        assert!(!d.send && d.value);
        let e = next_ignore_send(&d.memo, false, false);
        assert!(e.send && !e.value);
    }

    #[test]
    fn zoom_key_format() {
        let base = ZoomKeyInput {
            explicit_h: true,
            font_scale: 1.0,
            overlay_scale: 1.5,
            width: "280px",
            height: "",
            inner_w: 1920.0,
            inner_h: 1080.0,
        };
        let k = overlay_panel_zoom_key(&base);
        // 字段顺序同 TS 键；浮点按位写整数（W-7：不经 f64 格式化）
        assert_eq!(
            k,
            format!(
                "1|{}|{}|280px||{}x{}",
                1.0_f64.to_bits(),
                1.5_f64.to_bits(),
                1920.0_f64.to_bits(),
                1080.0_f64.to_bits()
            )
        );
        let again = base;
        assert_eq!(overlay_panel_zoom_key(&again), k, "同输入同键");
        // 去重语义：任一字段变了键就变（含 ±0 之分，同改前 `Display` 的 "0" / "-0"）
        let variants = [
            ZoomKeyInput {
                explicit_h: false,
                ..base
            },
            ZoomKeyInput {
                font_scale: 1.15,
                ..base
            },
            // 相邻的下一个 f64：改前 `Display` 也能区分的最小改动
            ZoomKeyInput {
                overlay_scale: f64::from_bits(1.5_f64.to_bits() + 1),
                ..base
            },
            ZoomKeyInput {
                width: "281px",
                ..base
            },
            ZoomKeyInput {
                height: "300px",
                ..base
            },
            ZoomKeyInput {
                inner_w: 1919.5,
                ..base
            },
            ZoomKeyInput {
                inner_h: 1081.0,
                ..base
            },
            ZoomKeyInput {
                inner_w: 0.0,
                ..base
            },
        ];
        let mut keys: Vec<String> = variants.iter().map(overlay_panel_zoom_key).collect();
        assert!(keys.iter().all(|v| *v != k), "{keys:?}");
        let neg_zero = overlay_panel_zoom_key(&ZoomKeyInput {
            inner_w: -0.0,
            ..base
        });
        assert_ne!(neg_zero, keys[7]);
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), variants.len(), "各变体互不相同");
    }

    /// overlayFp「turnProgressScale：0–100 → 0–1 并夹紧，非有限数归 0」逐点（r15-test-ledger G09：`small_helpers` 只取了
    /// 50 / 250 / NaN，这里补 0 / 100 / 140 / -5）。
    #[test]
    fn turn_progress_scale_ports_ts_vectors() {
        near(turn_progress_scale(0.0), 0.0);
        near(turn_progress_scale(50.0), 0.5);
        near(turn_progress_scale(100.0), 1.0);
        near(turn_progress_scale(140.0), 1.0);
        near(turn_progress_scale(-5.0), 0.0);
        near(turn_progress_scale(f64::NAN), 0.0);
    }

    /// rendererShared「OVERLAY_IGNORE_CLOSEST_SEL：固定态提示条 .pop-pin-hint 可点击」与「衍生牌完整卡面 .pop-rel-card
    /// 可点击」（r15-test-ledger §4.3）：两项都在穿透白名单里；它们不是拖柄，锁定态的矩形选择器也照样上报。
    #[test]
    fn pinned_pop_hint_and_related_cards_stay_clickable() {
        let all = selectors(OVERLAY_IGNORE_CLOSEST_SEL);
        let locked = selectors(overlay_rect_selector(true));
        for sel in [".pop-pin-hint", ".pop-rel-card"] {
            assert!(all.contains(&sel), "{sel} 不在穿透白名单里");
            assert!(locked.contains(&sel), "锁定态不该剔掉 {sel}");
        }
    }

    /// 真机缺陷 #12：舞台「拖到 P → 存设置 → 重载」的往返，与本次真机已存 `overlayPosArena` 的落点。
    /// 量纲：`x` / `y` 与锚点都按 WebView 的 CSS 像素（`innerWidth` / `innerHeight`）——drag.rs `commit_drag` 写
    /// `offsetLeft` / `offsetTop` + 舞台自身宽，落位读同一组 `inner_size`；150% DPI 下 2560×1344 物理像素 = 1706.67×896。
    /// 「悬浮层大小」只进格内字号（`--arena-draft-font-scale`），不进舞台几何与锚点，所以缩放 1.0 / 1.1 同一结果。
    #[test]
    fn wp18_stage_drag_roundtrip_and_saved_offset() {
        let views = [
            (2560.0 / 1.5, 1344.0 / 1.5),
            (2560.0, 1344.0),
            (2560.0, 1392.0),
            (2560.0 / 1.5, 1392.0 / 1.5),
        ];
        for (w, h) in views {
            let rect = arena_draft_stage_rect(w, h);
            let drops = [
                (0.0, 0.0),
                (137.0, 41.0),
                (rect.default_x, 0.0),
                (w - 61.0, h - 61.0),
            ];
            for (x, y) in drops {
                let p = Xy { x, y };
                let saved = OverlayPixelPos {
                    x,
                    y,
                    anchor: Some(overlay_anchor_from_pixel(
                        p,
                        rect.width,
                        w,
                        h,
                        AnchorMode::Center,
                    )),
                };
                let back = arena_draft_stage_pos(Some(&saved), &rect, w, h, 60.0);
                assert!(
                    (back.x - x).abs() <= 1.0 && (back.y - y).abs() <= 1.0,
                    "{w}×{h} ({x},{y}) → ({},{})",
                    back.x,
                    back.y
                );
            }
        }
        // 本次真机的已存值：在 2560×1392 CSS 视口下由 (1097, 76) 算出（舞台宽 1949，中线偏右 791.5 px = 0.56861 H）
        let rect = arena_draft_stage_rect(2560.0, 1392.0);
        assert_eq!(rect.width, 1949.0);
        let a = overlay_anchor_from_pixel(
            Xy { x: 1097.0, y: 76.0 },
            rect.width,
            2560.0,
            1392.0,
            AnchorMode::Center,
        );
        near_anchor(&a, OverlayAnchorEdge::Center, 0.56861, 0.0546);
        let saved = OverlayPixelPos {
            x: 1097.0,
            y: 76.0,
            anchor: Some(a),
        };
        near_xy(
            arena_draft_stage_pos(Some(&saved), &rect, 2560.0, 1392.0, 60.0),
            1097.0,
            76.0,
        );
        // 换到本次真机的 1706.67×896：舞台宽 1254、默认左缘 226；按锚点左缘 736、上缘 49，即整块右移 510 px（56.9vh）、
        // 下移 49 px（5.5vh）——三列评分格（列宽 80vh ÷ 3 = 26.7vh）右移两列多，与截图「偏到候选卡右下方」同量级
        let (w, h) = (2560.0 / 1.5, 1344.0 / 1.5);
        let rect = arena_draft_stage_rect(w, h);
        assert_eq!((rect.width, rect.default_x), (1254.0, 226.0));
        near_xy(
            arena_draft_stage_pos(Some(&saved), &rect, w, h, 60.0),
            736.0,
            49.0,
        );
        // 复位（设置页「复位悬浮层布局」/ 面板「复位位置」写的 {-1,-1}，不带锚点）回默认居中
        near_xy(
            arena_draft_stage_pos(Some(&pos(-1.0, -1.0)), &rect, w, h, 60.0),
            226.0,
            0.0,
        );
    }
}
