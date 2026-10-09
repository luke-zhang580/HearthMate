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
//! 舞台根节点的内联 `style` 只由本模块写（[`install_stage_style`]：TS `layoutStage` / `layoutMulliganStage`）。几何
//! 照 TS 的待回显口径（WASM-BRIEF-w4 §10 w4-frame 条，w4-parity-audit-b §9-10）：拖动中（`drag::pointer_held`）几何
//! 整帧不碰、只写自定义属性；松手到设置回显之前用提交值（`drag::pending_pixel_untracked`）；回显同值或超时（宿主拒写 /
//! 夹取）后回到设置值——舞台随之弹回。写不写按节点上**当前**的行内值比（不按「上次自己写的值」去重：拖柄引擎拖动时
//! 直接改 left / top，按自记账比会漏掉弹回与下一局的复位）。拖柄交给 w4-frame 的 `bind_stage_drag`。
//! `#opp-hand-markers` 不挂 `.panel`（[LOCK]：命中矩形按 `.panel` 上报，整条透明带会变成点击黑洞）。独立面板窗
//! （`?panel=`）里两块恒不出（TS `ui.soloPanel` 早退）。

mod hand_markers;
mod mulligan;

pub(crate) use hand_markers::OppHandMarkers;
pub(crate) use mulligan::MulliganStage;

use hm_contract::types::OverlayPixelPos;
use leptos::prelude::*;

use crate::overlay::drag::{pending_pixel_untracked, pointer_held};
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

/// 本次要写的属性（`(属性名, 值)`，先后同 TS：留牌舞台先自定义属性后几何，标记层先几何后自定义属性）。`current` 读节点
/// 上当前的行内值，相同的跳过（TS 几何键相同整帧不碰；写同值的自定义属性在 TS 里也是空操作）。`held` = 舞台正被
/// 拖着：几何归指针管，只剩自定义属性（TS `layoutStage` 早退，`--ohm-scale` / `--mulligan-font-scale` 照写）。
fn stage_style_writes(
    next: &StageStyle,
    held: bool,
    current: impl Fn(&str) -> String,
) -> Vec<(&'static str, &str)> {
    let var = (next.var_name, next.var_value.as_str());
    let geom = GEOM_PROPS
        .iter()
        .copied()
        .zip(next.geom.iter().map(String::as_str))
        .filter(|_| !held);
    let ordered: Vec<(&'static str, &str)> = if next.var_first {
        std::iter::once(var).chain(geom).collect()
    } else {
        geom.chain(std::iter::once(var)).collect()
    };
    ordered
        .into_iter()
        .filter(|(name, value)| current(name) != *value)
        .collect()
}

/// 把舞台样式写进根节点（CSSOM，CSP 不放行内联 `style="…"`）：只写与节点当前值不同的属性。
fn apply_stage_style(el: &web_sys::HtmlElement, next: &StageStyle, held: bool) {
    let style = web_sys::HtmlElement::style(el);
    let writes = stage_style_writes(next, held, |name| {
        style.get_property_value(name).unwrap_or_default()
    });
    for (name, value) in writes {
        let _set = style.set_property(name, value);
    }
}

/// 舞台根节点的样式写入（TS `layoutStage` / `layoutMulliganStage`）：只在显示时写（TS 收起只挂 `.hidden`、不碰
/// style）；`style` 按节点算本帧该落的样式（位置先过待回显，见模块头），读设置 / 客户区即订阅。`pointer_held` 订阅
/// 拖拽纪元：松手提交、待回显超时都会再跑一次——超时那次按设置值重算，节点停在拖到的位置时即被写回（宿主拒写弹回）。
/// 节点还没挂上时等 `NodeRef` 通知。
fn install_stage_style(
    stage: NodeRef<leptos::html::Div>,
    shown: Memo<bool>,
    style: impl Fn(&web_sys::Element) -> Option<StageStyle> + 'static,
) {
    Effect::new(move |_| {
        if !shown.get() {
            return;
        }
        let Some(el) = stage.get() else {
            return;
        };
        let node: &web_sys::Element = &el;
        let held = pointer_held(node);
        if let Some(next) = style(node) {
            apply_stage_style(&el, &next, held);
        }
    });
}

/// 舞台本帧该用的设置位置（TS `resolvePendingPos(stage, saved)`）：松手到回显之前用提交值；回显同值或超时后回到
/// `saved`。拖拽纪元由 [`install_stage_style`] 里的 `pointer_held` 订阅，这里不再订阅。
fn stage_pos(el: &web_sys::Element, saved: OverlayPixelPos) -> OverlayPixelPos {
    pending_pixel_untracked(el, saved)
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

    /// 节点上当前的行内值（`get_property_value`）：表里没有的属性读出空串，同 CSSOM。
    fn dom<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> String + 'a {
        move |name: &str| -> String {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| (*v).to_owned())
                .unwrap_or_default()
        }
    }

    fn names(writes: &[(&'static str, &str)]) -> Vec<&'static str> {
        writes.iter().map(|(n, _)| *n).collect()
    }

    /// TS `layoutStage` 的「几何键相同整帧不碰」改按节点当前值比：同值不写、只写变了的属性；首次（节点上什么都没有）
    /// 全写，先后同 TS（留牌舞台先 `--mulligan-font-scale` 后几何）。
    #[test]
    fn stage_style_writes_only_what_differs_from_the_node() {
        let a = style(1.0, 204.0);
        assert_eq!(
            names(&stage_style_writes(&a, false, dom(&[]))),
            ["--mulligan-font-scale", "width", "height", "left", "top"]
        );
        let on_node = [
            ("--mulligan-font-scale", "1"),
            ("width", "1512px"),
            ("height", "1080px"),
            ("left", "204px"),
            ("top", "0px"),
        ];
        assert!(
            stage_style_writes(&a, false, dom(&on_node)).is_empty(),
            "同值：整帧不碰"
        );
        // 只挪了位置：只写 left
        assert_eq!(
            stage_style_writes(&style(1.0, 300.0), false, dom(&on_node)),
            [("left", "300px")]
        );
        // 只改字号倍率：只写自定义属性
        assert_eq!(
            stage_style_writes(&style(1.1, 204.0), false, dom(&on_node)),
            [("--mulligan-font-scale", "1.1")]
        );
        // 标记层：先几何后 `--ohm-scale`
        let ohm = StageStyle {
            var_name: "--ohm-scale",
            var_first: false,
            ..style(1.0, 204.0)
        };
        assert_eq!(
            names(&stage_style_writes(&ohm, false, dom(&[]))),
            ["width", "height", "left", "top", "--ohm-scale"]
        );
    }

    /// w4-parity-audit-b §9-10：拖柄引擎拖动时直接改节点的 left / top；宿主拒写（无回显、1.5 s 超时）后本帧样式回到
    /// 设置值，与「上次自己写的值」相同——按自记账比会漏写、舞台停在拖到的位置；按节点当前值比则写回（弹回）。下一局
    /// 收起再显示同理（节点上留着拖到的位置）。
    #[test]
    fn stage_bounces_back_when_the_node_was_dragged_elsewhere() {
        let saved = style(1.0, 204.0);
        let dragged = [
            ("--mulligan-font-scale", "1"),
            ("width", "1512px"),
            ("height", "1080px"),
            ("left", "530px"),
            ("top", "41px"),
        ];
        assert_eq!(
            stage_style_writes(&saved, false, dom(&dragged)),
            [("left", "204px"), ("top", "0px")]
        );
    }

    /// 拖动中（`pointer_held`）几何归指针管、整帧不碰，自定义属性照写（TS `layoutStage` 早退在前、`--ohm-scale` 在后）。
    #[test]
    fn held_stage_only_writes_the_custom_property() {
        let next = style(1.2, 204.0);
        assert_eq!(
            stage_style_writes(&next, true, dom(&[("left", "530px")])),
            [("--mulligan-font-scale", "1.2")]
        );
        let same = [("--mulligan-font-scale", "1.2")];
        assert!(stage_style_writes(&next, true, dom(&same)).is_empty());
    }

    /// A10 白名单：W 待 hm-browser 场景替代：留牌舞台 / 标记层各拖一次、宿主不回显，拖动中只写自定义属性，松手停在
    /// 拖到处，1.5 s 超时后 left / top 弹回设置值。
    ///
    /// 源码锁：样式写入先问 `pointer_held`（同时订阅拖拽纪元：松手 / 超时再跑），位置过 `pending_pixel_untracked`；
    /// 两块舞台都经 [`stage_pos`] 取位置，不直接读设置坐标。写入层（[`stage_style_writes`]）由上面三条行为用例覆盖；
    /// 拖拽纪元与待回显表按节点记账（`web_sys::Element`），原生测试驱动不了。
    #[test]
    fn stage_style_is_wired_to_pending_echo() {
        let src = include_str!("mod.rs");
        let install = src
            .split("fn install_stage_style(")
            .nth(1)
            .and_then(|s| s.split("\n}\n").next())
            .unwrap_or_default();
        assert!(install.contains("pointer_held(node)"));
        assert!(install.contains("if !shown.get()"));
        for (file, src) in [
            ("mulligan.rs", include_str!("mulligan.rs")),
            ("hand_markers.rs", include_str!("hand_markers.rs")),
        ] {
            assert!(src.contains("stage_pos(el,"), "{file} 位置要过待回显");
            assert!(
                src.contains("install_stage_style(stage_ref, shown,"),
                "{file}"
            );
        }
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
