//! hm-ui：HearthMate 渲染层 Rust→WASM 重写（Leptos CSR，trunk 出包，编译目标 wasm32-unknown-unknown）。
//! IR2 台账 `ir2/raw/C.md` §4（选型：Leptos CSR + trunk + 手写 wasm-bindgen 桥、仍经 `window.__TAURI__`）
//! 与 §5.1（批次）。批 1–2 期间出货的仍是 TS 主窗（批 3 末主窗整窗切换）；本 crate 被根工作区 `exclude`。
//!
//! 入口按「主窗 main + 悬浮层 overlay」组织（C.md §4.5），**两个 wasm 包**（w-size 报告 §3.5 / §10.5：悬浮层窗
//! 最多 5 个 webview 各实例化一次，只该载自己的代码）。本库放全部模块，两个 bin 各调一个入口函数，悬浮层包的
//! 调用图里没有主窗页面，链接期就被剥掉：
//! - [`run_main_window`]（bin `hm-ui`，`index.html`）：主窗壳 [`app::MainApp`]——侧栏导航、页签路由（`pages`）、
//!   横幅栈、反馈宿主（[`feedback`]）、卡牌大图宿主；
//! - [`run_overlay_window`]（bin `hm-ui-overlay`，`overlay.html`）：悬浮层卡组面板 PoC（[`overlay`]，批 4 正式实现）；
//!   `?page=status` 时是状态页结论条 PoC（[`status`]，帧耗时打点页）。
//!
//! 选包在 `boot.js`（`index.html` 的 `?page=overlay|status` 或窗口 label ≠ `main` 时改载悬浮层包，规则同
//! [`boot::Params`]），包内选页见 [`boot::Entry`]。构建与产物文件名见 `README.md`。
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
mod timers;
mod ui_text;
mod value_de;

// 源码门禁（原生单测）：i18n 键存在性、`view!` 属性值里的裸 `>`（r14-p3-misc）
#[cfg(test)]
mod size_main_tests;
#[cfg(test)]
mod source_gate_tests;

use leptos::prelude::*;

use crate::app::MainApp;

/// 两个包共用的启动前半段：panic hook、致命兜底、URL 参数（按本包入口定页）。
fn start(entry: boot::Entry) -> boot::Params {
    // panic 文本打到控制台（wasm 里默认只有 `unreachable`）
    console_error_panic_hook::set_once();
    // 全局致命兜底（TS `bindFatalHandlers`，R-02）：window error / unhandledrejection 与 panic（挂在上一行的
    // hook 之后）→ 顶部致命横幅 + `renderer-log` 落主进程日志；须在挂载之前
    fatal::install();
    boot::Params::from_location(entry)
}

/// 主窗包入口（bin `hm-ui`）。
pub fn run_main_window() {
    let params = start(boot::Entry::Main);
    // 就绪闸门只给 PoC 帧驱动用；样式表 / 图标的回调各自持有引用
    let _ready = boot::prepare_document(&params);
    let has_host = params.tauri;
    let sample_lang = params.lang;
    leptos::mount::mount_to_body(
        move || view! { <MainApp has_host=has_host sample_lang=sample_lang/> },
    );
}

/// 悬浮层包入口（bin `hm-ui-overlay`）：悬浮层 PoC，`?page=status` 时是状态页 PoC。
pub fn run_overlay_window() {
    let params = start(boot::Entry::Overlay);
    let ready = boot::prepare_document(&params);
    leptos::mount::mount_to_body(move || match params.page {
        boot::Page::Status => status::page(params, ready).into_any(),
        boot::Page::Main | boot::Page::Overlay => overlay::page(params, ready).into_any(),
    });
}
