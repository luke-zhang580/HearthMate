//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：校准层 `#calib-zones`（O-07f）。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-tools 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-tools 的版本）。

use leptos::prelude::*;

/// `#calib-zones`（桩：空。§4.5 写在 `tools.rs`，w4-tools 实际放在本文件，壳按 `calib::CalibZones` 调）。
#[component]
pub(crate) fn CalibZones() -> impl IntoView {}
