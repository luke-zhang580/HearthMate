//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：两面板共用的 HUD 区块 + 贴屏奥秘候选浮窗。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-opp-b 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-opp-b 的版本）。

use leptos::prelude::*;

/// 我方 / 对方。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Mine,
    Opp,
}

/// 奥秘区块（桩：空）。
#[component]
pub(crate) fn SecretsSection(solo: bool) -> impl IntoView {
    let _ = solo;
}

/// 墓地区块（桩：空）。
#[component]
pub(crate) fn GraveSection(side: Side, solo: bool) -> impl IntoView {
    let _ = (side, solo);
}

/// 持续物区块（桩：空）。
#[component]
pub(crate) fn EffectsSection(side: Side, solo: bool) -> impl IntoView {
    let _ = (side, solo);
}

/// 入场序区块（桩：空）。
#[component]
pub(crate) fn PlayOrderSection(side: Side, solo: bool) -> impl IntoView {
    let _ = (side, solo);
}

/// 发现区块（桩：空）。
#[component]
pub(crate) fn DiscoverSection(solo: bool) -> impl IntoView {
    let _ = solo;
}

/// 血量胶囊（进 `#deck-hp` / `#opp-hp`，桩：空）。
#[component]
pub(crate) fn HeroHpPills(side: Side) -> impl IntoView {
    let _ = side;
}

/// 骨架里的 `#secret-cands`（桩：空）。
#[component]
pub(crate) fn SecretCandsFloat() -> impl IntoView {}
