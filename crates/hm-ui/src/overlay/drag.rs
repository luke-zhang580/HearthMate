//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：拖拽 / 拉伸 / 待回显。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-frame 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-frame 的版本）。

use leptos::prelude::*;

/// 贴屏舞台拖柄写回哪个设置键（§4.3）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StageKey {
    Mulligan,
    Arena,
    OppHandMarkers,
}

/// 贴屏舞台的拖柄（桩：不绑）。面板包统一按 `super::drag::bind_stage_drag` 调。
pub(crate) fn bind_stage_drag(
    key: StageKey,
    stage: NodeRef<leptos::html::Div>,
    handle: NodeRef<leptos::html::Div>,
) {
    let _ = (key, stage, handle);
}
