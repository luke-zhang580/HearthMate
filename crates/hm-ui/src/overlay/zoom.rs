//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：悬浮层卡牌大图宿主 / 协同高亮 / 内存读卡悬停 / meta 行 / 文字浮窗。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-zoom 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-zoom 的版本）。

use leptos::prelude::*;

/// 骨架 `#card-pop` 位置的卡牌大图宿主（桩：空）。
#[component]
pub(crate) fn OverlayZoom() -> impl IntoView {}

/// 面板重建后重涂协同高亮（桩：空操作）。壳在每帧 rAF 末尾调。
pub(crate) fn synergy_repaint() {}

/// 文字浮窗（TS `showTextPop`；桩：空操作，签名以 w4-zoom 为准）。
pub(crate) fn show_text_pop(title: &str, body: &str, anchor: &web_sys::HtmlElement) {
    let _ = (title, body, anchor);
}

/// 自定义内容的文字浮窗（桩：空操作，签名以 w4-zoom 为准）。
pub(crate) fn show_text_pop_custom(anchor: &web_sys::HtmlElement) {
    let _ = anchor;
}

/// 收起文字浮窗（TS `hideTextPop`；桩：空操作）。
pub(crate) fn hide_text_pop() {}

/// 文字浮窗开着没有（桩：恒 `false`）。
pub(crate) fn text_pop_open() -> bool {
    false
}
