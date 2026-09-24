//! hm-ui：HearthMate 渲染层 Rust→WASM 重写的 PoC 骨架（Leptos CSR，trunk 出包，编译目标
//! wasm32-unknown-unknown）。IR2 台账 `ir2/raw/C.md` §4（选型：Leptos CSR + trunk + 手写 wasm-bindgen
//! 桥、仍经 `window.__TAURI__`）与 §5.1 批 0 ⑤（骨架 + PoC 实测 §4 标 ⚑ 的数值）。
//!
//! **不接入现有构建、发布与 CI**：本 crate 被根工作区 `exclude`，产品行为零变化。
//!
//! 两个 PoC 页面共用一个 trunk 入口（`index.html`），按 `?page=` 选根组件：
//! - `overlay`（缺省）：悬浮层卡组面板（若干卡牌行 + 计数），见 [`overlay`]；
//! - `status`：主窗状态页结论条，见 [`status`]。
//!
//! 帧驱动与打点见 [`perf`]；URL 参数见 [`boot::Params`]；实测命令见 `README.md`。

mod boot;
mod bridge;
mod contract;
mod i18n;
mod overlay;
mod perf;
mod status;

use leptos::prelude::*;

fn main() {
    // panic 文本打到控制台（wasm 里默认只有 `unreachable`）；批 1 再经 `renderer-log` 命令转给宿主日志
    console_error_panic_hook::set_once();
    let params = boot::Params::from_location();
    let ready = boot::prepare_document(&params);
    leptos::mount::mount_to_body(move || match params.page {
        boot::Page::Overlay => overlay::page(params, ready).into_any(),
        boot::Page::Status => status::page(params, ready).into_any(),
    });
}
