//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：工具条按钮委托 / 弹层 / 一次性提示 / 锁角标 / 下一套卡组。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-tools 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-tools 的版本）。

use leptos::prelude::*;

use super::ctx::PanelName;

/// 面板副标题行右端的 `.panel-tools`（桩：空）。
#[component]
pub(crate) fn PanelTools(panel: PanelName) -> impl IntoView {
    let _ = panel;
}

/// `.panel-tools` 之后的 `.tools-pop` / `.tip-once` 两个兄弟节点（桩：空）。
#[component]
pub(crate) fn PanelToolPops(panel: PanelName) -> impl IntoView {
    let _ = panel;
}

/// `#calib-zones`（桩：空）。
#[component]
pub(crate) fn CalibZones() -> impl IntoView {}

/// `#streamer-mask` + `#streamer-mask-bg`（桩：空）。
#[component]
pub(crate) fn StreamerMasks() -> impl IntoView {}

/// `.lock-badge` / `[data-tip]` / 弹层外点击收起的全局委托（桩：空操作）。
pub(crate) fn install_tool_delegates() {}

/// 收起工具弹层 / 图例 / 卡牌大图 / 自绘说明（TS `collapseFloatingPops`；桩：空操作）。
pub(crate) fn collapse_floating_pops() {}

/// 解锁后把工具条亮几秒（TS `flashPanelTools` 的视觉部分；桩：空操作）。
pub(crate) fn flash_panel_tools() {}
