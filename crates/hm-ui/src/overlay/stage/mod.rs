//! 悬浮层贴屏舞台（WASM 批 4，包 w4-stage；WASM-BRIEF-w4 §3「w4-stage」、§4.5）：
//!
//! - [`MulliganStage`]（`#mulligan-stage`，O-04）：留牌评分格叠在游戏换牌展示牌上方，TS
//!   `overlayConstructed/mulligan.ts`；
//! - [`OppHandMarkers`]（`#opp-hand-markers`，O-07d）：对手手牌扇形上每张一枚胶囊，TS
//!   `overlayConstructed/oppHandMarkers.ts`。
//!
//! 两块都只读宿主 VM：显隐门是 `OverlayVM.panels.{mulliganStage, oppHandMarkers}`，内容是
//! `OverlayVM.mulligan`（`MulliganStageVM`）/ `OverlayVM.handMarkers`（`OppHandMarkersVM`，与 `opp.hand` 同下标）。
//! 前端只做「只能前端排版」的部分（O-07e 舞台几何，照 TS）：舞台矩形与落位（`overlay::geometry`）、扇形偏移、
//! 拥挤错排（量胶囊实测盒，在 `request_animation_frame` 里量、写 `margin-top`）。
//!
//! 舞台根节点的内联 `style` 只由本模块写（[`install_stage_style`]：TS `layoutStage` / `layoutMulliganStage` 的
//! 「几何键没变整帧不碰」——键没变就不写，拖动中由拖柄引擎直接改 left / top，帧推送不会把舞台拽回原位）；拖柄
//! 交给 w4-frame 的 `bind_stage_drag`。`#opp-hand-markers` 不挂 `.panel`（[LOCK]：命中矩形按 `.panel` 上报，
//! 整条透明带会变成点击黑洞）。独立面板窗（`?panel=`）里两块恒不出（TS `ui.soloPanel` 早退）。

mod hand_markers;
mod mulligan;

pub(crate) use hand_markers::OppHandMarkers;
pub(crate) use mulligan::{mulligan_avoid_rects, MulliganStage};

use leptos::prelude::*;

use crate::overlay::geometry::{StageRect, Xy};
use crate::pages::js_num;

/// 舞台拖过之后夹进视口至少留出的可抓宽度（TS `arenaDraftStagePos` 的缺省 `margin = 60`）。
const STAGE_MARGIN: f64 = 60.0;

/// 像素长度（TS 模板串 `` `${v}px` ``：数字按 JS `String(number)` 写）。
fn px(v: f64) -> String {
    format!("{}px", js_num(v))
}

/// 舞台根节点的内联样式：四个几何属性（TS 几何键 `${width}x${height}@${x},${y}`）+ 一个自定义属性
/// （留牌舞台 `--mulligan-font-scale`、标记层 `--ohm-scale`）。
#[derive(Clone, Debug, PartialEq)]
struct StageStyle {
    /// 自定义属性名
    var_name: &'static str,
    /// 自定义属性值（JS `String(number)`）
    var_value: String,
    /// 自定义属性先于几何写（留牌舞台：TS 先 `setProperty('--mulligan-font-scale')` 再 `layoutMulliganStage`）；
    /// 标记层是先几何后 `--ohm-scale`
    var_first: bool,
    /// width / height / left / top（已带 px）
    geom: [String; 4],
}

impl StageStyle {
    fn new(
        var_name: &'static str,
        var_value: f64,
        var_first: bool,
        rect: &StageRect,
        pos: Xy,
    ) -> Self {
        Self {
            var_name,
            var_value: js_num(var_value),
            var_first,
            geom: [px(rect.width), px(rect.height), px(pos.x), px(pos.y)],
        }
    }
}

/// 几何四属性的 CSS 名，顺序同 TS（width → height → left → top）。
const GEOM_PROPS: [&str; 4] = ["width", "height", "left", "top"];

/// 本次要写哪几段：`(自定义属性, 几何)`。上一次写过的值相同就不写（TS 几何键相同整帧不碰；自定义属性只在变了时写，
/// 写同值在 TS 里也是空操作）。
fn stage_style_writes(prev: Option<&StageStyle>, next: &StageStyle) -> (bool, bool) {
    let var = prev.is_none_or(|p| p.var_name != next.var_name || p.var_value != next.var_value);
    let geom = prev.is_none_or(|p| p.geom != next.geom);
    (var, geom)
}

/// 把舞台样式写进根节点（CSSOM，CSP 不放行内联 `style="…"`）。顺序照 TS，属性在 `style` 里的先后与 TS 构建一致。
fn apply_stage_style(el: &web_sys::HtmlElement, prev: Option<&StageStyle>, next: &StageStyle) {
    let (var, geom) = stage_style_writes(prev, next);
    let style = el.style();
    let write_var = || {
        let _set = style.set_property(next.var_name, &next.var_value);
    };
    if var && next.var_first {
        write_var();
    }
    if geom {
        for (name, value) in GEOM_PROPS.iter().zip(&next.geom) {
            let _set = style.set_property(name, value);
        }
    }
    if var && !next.var_first {
        write_var();
    }
}

/// 舞台根节点的样式写入：`style` 为 `None`（从未显示过）时不写；收起时调用方让 `style` 保持上次的值（TS 收起只挂
/// `.hidden`，不清 style）。节点还没挂上时不记账，挂上后的下一次运行补写。
fn install_stage_style(stage: NodeRef<leptos::html::Div>, style: Memo<Option<StageStyle>>) {
    Effect::new(move |prev: Option<Option<StageStyle>>| {
        let prev = prev.flatten();
        let next = style.get();
        let (Some(el), Some(n)) = (stage.get(), next.as_ref()) else {
            return prev;
        };
        apply_stage_style(&el, prev.as_ref(), n);
        next
    });
}

/// 「收起时保留上次的值」：显示时取 `now()`，否则沿用上一次（TS 只在显示路径上写的属性，收起后原样留在节点上）。
fn sticky<T: Clone>(
    shown: bool,
    prev: Option<&Option<T>>,
    now: impl FnOnce() -> Option<T>,
) -> Option<T> {
    let last = || prev.cloned().flatten();
    if shown {
        now().or_else(last)
    } else {
        last()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn style(var: f64, x: f64) -> StageStyle {
        let rect = StageRect {
            width: 1512.0,
            height: 1080.0,
            default_x: 204.0,
            default_y: 0.0,
        };
        StageStyle::new("--mulligan-font-scale", var, true, &rect, Xy { x, y: 0.0 })
    }

    #[test]
    fn stage_style_formats_like_ts_template_strings() {
        let s = style(1.25, 204.0);
        assert_eq!(s.var_value, "1.25");
        assert_eq!(s.geom, ["1512px", "1080px", "204px", "0px"]);
        // 带锚点折算出的小数坐标照 JS `String(number)` 写
        let s = style(1.0, 12.5);
        assert_eq!(s.var_value, "1");
        assert_eq!(s.geom[2], "12.5px");
    }

    #[test]
    fn stage_style_writes_only_what_changed() {
        let a = style(1.0, 204.0);
        // 首次：两段都写
        assert_eq!(stage_style_writes(None, &a), (true, true));
        // 同值：整帧不碰（TS 几何键相同早退）
        assert_eq!(stage_style_writes(Some(&a), &a.clone()), (false, false));
        // 只挪了位置：只写几何
        assert_eq!(
            stage_style_writes(Some(&a), &style(1.0, 300.0)),
            (false, true)
        );
        // 只改字号倍率：只写自定义属性
        assert_eq!(
            stage_style_writes(Some(&a), &style(1.1, 204.0)),
            (true, false)
        );
    }

    #[test]
    fn sticky_keeps_last_value_while_hidden() {
        let prev = Some(Some(3_usize));
        assert_eq!(sticky(true, prev.as_ref(), || Some(4)), Some(4));
        assert_eq!(sticky(false, prev.as_ref(), || Some(4)), Some(3));
        // 显示但算不出（首帧前没有设置）：沿用上次
        assert_eq!(sticky(true, prev.as_ref(), || None), Some(3));
        assert_eq!(sticky::<usize>(false, None, || Some(4)), None);
    }
}
