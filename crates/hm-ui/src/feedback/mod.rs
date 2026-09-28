//! M-09 反馈通道（台账 C.md §1.1 M-09；FINAL-SPEC v1.1 §4.3 四通道）：toast、确认框、说明框宿主。
//!
//! 页面只用函数接口（WASM-BRIEF-w1 §2 约定签名）：
//! - [`toast`] / [`toast_with_action`]（另有全参数的 [`toast_opts`]：常驻条等）；
//! - [`confirm`]`(ConfirmSpec) -> bool`（TS `confirmByKey('clearDeck')` 的写法：标题 / 正文 / 确认键取
//!   `modal.<id>.title` / `.body` / `.confirm`，确认键缺译时留空串 = 通用「确定」）。
//!
//! 宿主组件 [`ToastHost`] / [`ModalHost`] / [`InfoHost`] 由主窗壳（`app::shell`）各挂一次，位置与
//! `index.html` 相同（`#app` 之后：`#main-card-pop` → `#toast-host` → `#hm-tip` → `#hm-info` → `#hm-modal`）。

mod modal;
mod toast;

pub use modal::{confirm, focus_active_heading, ConfirmSpec, InfoHost, ModalHost};
pub use toast::{toast, toast_opts, toast_with_action, ToastHost, ToastKind, ToastOpts};
