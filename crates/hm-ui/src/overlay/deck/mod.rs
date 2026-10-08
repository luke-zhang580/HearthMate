//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：O-01 卡组面板 `#deck-panel`。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-deck 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-deck 的版本）。

use leptos::prelude::*;

/// 整块 `#deck-panel`（桩：空）。
#[component]
pub(crate) fn DeckPanel(solo: bool) -> impl IntoView {
    let _ = solo;
}

/// 告警行（卡组 / 对手 / 战棋三面板同形，桩：空）。
#[component]
pub(crate) fn AlertLine(
    id: &'static str,
    alerts: Signal<Vec<hm_contract::deck_panel::PanelAlertVM>>,
) -> impl IntoView {
    let _ = (id, alerts);
}
