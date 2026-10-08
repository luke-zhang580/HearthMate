//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：`#hm-tip` 自绘 tooltip 委托。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-tools 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-tools 的版本）。

/// 装自绘 tooltip 委托（TS `installTips`；桩：空操作）。壳挂载时调一次。
pub(crate) fn install_tips() {}

/// 收起自绘说明（TS `hideTip`；桩：空操作）。壳在 Alt 窥视退出时调。
pub(crate) fn hide_tip() {}
