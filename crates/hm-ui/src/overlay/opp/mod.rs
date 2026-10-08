//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：O-02 对手面板 `#opp-panel`。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-opp-a 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-opp-a 的版本）。

use leptos::prelude::*;

/// 整块 `#opp-panel`（桩：空）。
#[component]
pub(crate) fn OppPanel(solo: bool) -> impl IntoView {
    let _ = solo;
}
