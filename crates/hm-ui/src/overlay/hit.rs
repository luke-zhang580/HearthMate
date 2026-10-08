//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：穿透 / 命中矩形上报 / 锁定同步 / Alt 窥视。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-frame 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-frame 的版本）。

use leptos::prelude::*;

/// 穿透：壳根上调用一次（桩：不上报）。
pub(crate) fn install_hit_testing(locked: Memo<bool>, peek: RwSignal<bool>) {
    let _ = (locked, peek);
}
