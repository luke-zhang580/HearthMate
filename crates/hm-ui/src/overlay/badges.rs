//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：计数徽章 O-03。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-badges 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-badges 的版本）。

use hm_contract::ipc::CounterSide;
use leptos::prelude::*;

/// `#deck-counters` / `#opp-counters` 整个容器（桩：空）。
#[component]
pub(crate) fn CounterBadges(side: CounterSide) -> impl IntoView {
    let _ = side;
}
