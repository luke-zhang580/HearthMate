//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：O-04 留牌舞台 + O-07d 对手手牌标记层。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-stage 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-stage 的版本）。

use leptos::prelude::*;

/// `#mulligan-stage`（桩：空）。
#[component]
pub(crate) fn MulliganStage() -> impl IntoView {}

/// `#opp-hand-markers`（桩：空）。
#[component]
pub(crate) fn OppHandMarkers() -> impl IntoView {}
