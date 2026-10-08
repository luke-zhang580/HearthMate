//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：O-06 竞技场三选一舞台 + 独立竞技场窗列表。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w5-arena 交付时整文件覆盖（合并时「双方新增」冲突一律取 w5-arena 的版本）。

use leptos::prelude::*;

/// `#arena-draft-stage`（全屏层，桩：空）。
#[component]
pub(crate) fn ArenaStage() -> impl IntoView {}

/// `#arena-draft-panel`（独立竞技场窗，桩：空）。
#[component]
pub(crate) fn ArenaDraftPanel(solo: bool) -> impl IntoView {
    let _ = solo;
}
