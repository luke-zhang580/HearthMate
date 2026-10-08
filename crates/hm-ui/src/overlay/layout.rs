//! **桩**（w4-shell 放，WASM-BRIEF-w4 §1.2 / §4）：落位 / 缩放 / 自动高 / 正文 zoom 适配。只含 §4 约定签名，函数体返回空视图 / `()`，让壳单独可编；
//! w4-frame 交付时整文件覆盖（合并时「双方新增」冲突一律取 w4-frame 的版本）。

use leptos::prelude::*;

use super::ctx::PanelName;

/// 客户区尺寸与当前有效缩放（§4.3）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Viewport {
    pub w: f64,
    pub h: f64,
    pub scale: f64,
    pub font_scale: f64,
}

/// 客户区与缩放的订阅句柄（桩：恒为 0 × 0、缩放 1）。
pub(crate) fn use_viewport() -> Memo<Viewport> {
    Memo::new(|_| Viewport {
        w: 0.0,
        h: 0.0,
        scale: 1.0,
        font_scale: 1.0,
    })
}

/// 面板根节点交给落位引擎（桩：不落位）。
pub(crate) fn bind_panel(p: PanelName, node: NodeRef<leptos::html::Div>, resizable: bool) {
    let _ = (p, node, resizable);
}

/// 内容高度变了：排一次正文 zoom 适配（桩：空操作）。
pub(crate) fn request_refit(p: PanelName) {
    let _ = p;
}
