//! 战绩页的折线小图（段位曲线 UI-13 / 战棋 MMR 曲线 F1-04 共用一份；对照
//! `src/renderer/src/appMatches/sparkline.ts`）。
//!
//! svg 按 `preserveAspectRatio="none"` 铺满卡宽，线宽 `non-scaling-stroke`；末点圆与末点标注会被非等比缩放
//! 拉成椭圆 / 扁字，所以是 HTML 按百分比定位的兄弟节点（样式见 main.css `.rank-spark*`）。文字替代写在外层
//! `.rank-spark-wrap`（`role=img`），svg 与点 / 标注对读屏隐藏。
//!
//! 几何是纯排版（宿主只给点序列），算法与 TS 逐步同序（同一组 IEEE 运算，`toFixed` 走
//! [`crate::pages::to_fixed`]），D2 截图逐像素可比。

use leptos::prelude::*;

use crate::pages::{js_num, to_fixed};

/// viewBox 宽。
const W: f64 = 320.0;
/// viewBox 高。
const H: f64 = 48.0;
/// 顶部留给末点标注的带（viewBox 单位）：数据画在带下方，标注总放得进这条带（IR2-E-13）。
const LABEL_BAND: f64 = 14.0;
/// 标注横向可能盖住的末段宽度（viewBox 宽 320 的 30%）。
const LABEL_SPAN: f64 = 96.0;

/// 一条折线的全部几何（属性值已按 TS 拼好）。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SparkGeom {
    /// `polygon.area` 的 `points`（首尾垂到底边闭合）
    pub(crate) area: String,
    /// `polyline` 的 `points`
    pub(crate) line: String,
    /// 末点圆的 `left` / `top`（百分比）
    pub(crate) dot_left: String,
    pub(crate) dot_top: String,
    /// 末点标注的 `left` / `top`（百分比）
    pub(crate) label_left: String,
    pub(crate) label_top: String,
}

/// `${((v / of) * 100).toFixed(2)}%`
fn pct(v: f64, of: f64) -> String {
    format!("{}%", to_fixed(v / of * 100.0, 2))
}

/// `${x.toFixed(1)},${y.toFixed(1)}`
fn point(x: f64, y: f64) -> String {
    format!("{},{}", to_fixed(x, 1), to_fixed(y, 1))
}

/// 折线几何（`buildSparkline` 的数值部分）；空序列返回 `None`（TS 调用方恒给 ≥ 2 个值）。
pub(crate) fn spark_geom(values: &[f64]) -> Option<SparkGeom> {
    if values.is_empty() {
        return None;
    }
    let min = values.iter().copied().fold(f64::INFINITY, f64::min);
    let max = values.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let span = (max - min).max(1.0);
    let steps = values.len().saturating_sub(1).max(1) as f64;
    let coords: Vec<(f64, f64)> = values
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let x = i as f64 / steps * (W - 4.0) + 2.0;
            let y = H - 4.0 - (v - min) / span * (H - 4.0 - LABEL_BAND);
            (x, y)
        })
        .collect();
    let (first_x, _) = *coords.first()?;
    let (last_x, last_y) = *coords.last()?;
    let pts: Vec<String> = coords.iter().map(|&(x, y)| point(x, y)).collect();
    // 模板串里的 `${h}`：整数 48 写 `48`
    let floor = js_num(H);
    let area = std::iter::once(format!("{},{floor}", to_fixed(first_x, 1)))
        .chain(pts.iter().cloned())
        .chain(std::iter::once(format!("{},{floor}", to_fixed(last_x, 1))))
        .collect::<Vec<_>>()
        .join(" ");
    // 标注底边落在它横向跨度（末段 LABEL_SPAN）内最高那个点之上 2 个单位（含末点自身，恒有值）
    let peak = coords
        .iter()
        .filter(|&&(x, _)| x >= last_x - LABEL_SPAN)
        .map(|&(_, y)| y)
        .fold(f64::INFINITY, f64::min);
    Some(SparkGeom {
        area,
        line: pts.join(" "),
        dot_left: pct(last_x, W),
        dot_top: pct(last_y, H),
        label_left: pct(last_x - 4.0, W),
        label_top: pct(peak - 2.0, H),
    })
}

/// `buildSparkline(values, ariaLabel, endLabel)`：`endLabel` 空串不画标注；空序列不出节点。
pub(crate) fn sparkline(values: &[f64], aria: String, end_label: String) -> Option<impl IntoView> {
    let SparkGeom {
        area,
        line,
        dot_left,
        dot_top,
        label_left,
        label_top,
    } = spark_geom(values)?;
    let label = (!end_label.is_empty()).then(move || {
        view! {
            <span
                class="rank-spark-label"
                aria-hidden="true"
                style:left=label_left
                style:top=label_top
            >
                {end_label}
            </span>
        }
    });
    Some(view! {
        <div class="rank-spark-wrap" role="img" aria-label=aria>
            <svg viewBox="0 0 320 48" preserveAspectRatio="none" class="rank-spark" aria-hidden="true">
                <polygon class="area" points=area></polygon>
                <polyline points=line vector-effect="non-scaling-stroke"></polyline>
            </svg>
            <span
                class="rank-spark-dot"
                aria-hidden="true"
                style:left=dot_left
                style:top=dot_top
            ></span>
            {label}
        </div>
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geometry_matches_ts_build_sparkline() {
        let g = spark_geom(&[10.0, 20.0, 30.0]).expect("三个点");
        // x = i/2·316 + 2；y = 44 − (v − 10)/20·30
        assert_eq!(g.line, "2.0,44.0 160.0,29.0 318.0,14.0");
        assert_eq!(g.area, "2.0,48 2.0,44.0 160.0,29.0 318.0,14.0 318.0,48");
        assert_eq!(g.dot_top, "29.17%", "14 / 48");
        // 末段 96 内只有末点（x = 318）：标注底边 = 14 − 2 = 12 → 25%
        assert_eq!(g.label_top, "25.00%");
    }

    #[test]
    fn label_sits_above_the_highest_point_of_the_tail() {
        // 末点是低点、末段里有更高的点：标注按末段最高点（y 最小）定位，不压在折线上（IR2-E-13）
        let values: Vec<f64> = (0..10).map(|i| if i == 8 { 100.0 } else { 0.0 }).collect();
        let g = spark_geom(&values).expect("十个点");
        // 第 8 点 x = 8/9·316 + 2 ≈ 282.9 ≥ 318 − 96，y = 14 → 标注 top = 12/48
        assert_eq!(g.label_top, "25.00%");
        assert_eq!(g.dot_top, "91.67%", "末点 y = 44");
    }

    #[test]
    fn flat_and_single_value_series_do_not_divide_by_zero() {
        let flat = spark_geom(&[5.0, 5.0]).expect("两个点");
        assert_eq!(flat.line, "2.0,44.0 318.0,44.0", "span 至少 1");
        let one = spark_geom(&[7.0]).expect("一个点");
        assert_eq!(one.line, "2.0,44.0", "steps 至少 1");
        assert_eq!(spark_geom(&[]), None);
    }
}
