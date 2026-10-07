//! hm-ui：HearthMate 渲染层 Rust→WASM 重写（Leptos CSR，trunk 出包，编译目标 wasm32-unknown-unknown）。
//! IR2 台账 `ir2/raw/C.md` §4（选型：Leptos CSR + trunk + 手写 wasm-bindgen 桥、仍经 `window.__TAURI__`）
//! 与 §5.1（批次）。批 1 期间出货的仍是 TS 主窗（批 3 末主窗整窗切换）；本 crate 被根工作区 `exclude`。
//!
//! 入口按「主窗 main + 悬浮层 overlay」组织（C.md §4.5），一个 wasm、按页选根组件（[`boot::Page`]）：
//! - `main`（Tauri 窗口 `main` / 无 label 时的缺省）：主窗壳 [`app::MainApp`]——侧栏导航、页签路由
//!   （卡组页 / 竞技场页 → `pages`，其余页签占位）、横幅栈、反馈宿主（[`feedback`]）、卡牌大图宿主；
//! - `overlay`（悬浮层 / 独立面板窗）：悬浮层卡组面板 PoC（[`overlay`]，批 4 正式实现）；
//! - `status`：状态页结论条 PoC（[`status`]，帧耗时打点页）。
//!
//! 模块归属（WASM-BRIEF-w1 §2）：`app` / `state` / `bridge` / `i18n` / `skin` / `feedback` 归 w1-shell，
//! `components`（公共卡牌行 + 卡牌大图）归 w1-cards，`pages`（卡组 / 竞技场 / 分享图）归 w1-pages；
//! `overlay` / `status` / `perf` 是 PoC 与性能打点（批 2 / 4 再替换）。URL 参数见 [`boot::Params`]。
//! [`fatal`] 是全局致命兜底（window error / unhandledrejection / panic → 顶部致命横幅 + `renderer-log`）。

mod app;
mod boot;
mod bridge;
mod components;
mod fatal;
mod feedback;
mod i18n;
mod overlay;
mod pages;
mod perf;
mod skin;
mod state;
mod status;
mod ui_text;

use leptos::prelude::*;

use crate::app::MainApp;

fn main() {
    // panic 文本打到控制台（wasm 里默认只有 `unreachable`）
    console_error_panic_hook::set_once();
    // 全局致命兜底（TS `bindFatalHandlers`，R-02）：window error / unhandledrejection 与 panic（挂在上一行的
    // hook 之后）→ 顶部致命横幅 + `renderer-log` 落主进程日志；须在挂载之前
    fatal::install();
    let params = boot::Params::from_location();
    let ready = boot::prepare_document(&params);
    leptos::mount::mount_to_body(move || match params.page {
        boot::Page::Main => {
            let has_host = params.tauri;
            let sample_lang = params.lang.clone();
            view! { <MainApp has_host=has_host sample_lang=sample_lang/> }.into_any()
        }
        boot::Page::Overlay => overlay::page(params, ready).into_any(),
        boot::Page::Status => status::page(params, ready).into_any(),
    });
}
