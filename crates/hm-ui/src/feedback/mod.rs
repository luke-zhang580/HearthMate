//! M-09 反馈通道（台账 C.md §1.1 M-09；FINAL-SPEC v1.1 §4.3 四通道）：toast、确认框、说明框。
//!
//! 页面只用函数接口（WASM-BRIEF-w1 §2 约定签名）：
//! - [`toast`] / [`toast_with_action`]（另有全参数的 [`toast_opts`]：常驻条等）；档位 [`ToastKind`] 与 TS
//!   `ui/toast.ts` 同为六态（ok / info / warn / err / sample / unknown）；
//! - [`confirm`]`(ConfirmSpec) -> bool`（TS `confirmByKey('clearDeck')` 的写法：标题 / 正文 / 确认键取
//!   `modal.<id>.title` / `.body` / `.confirm`，确认键缺译时留空串 = 通用「确定」）；
//! - [`prompt`]`(PromptSpec) -> Option<String>`（TS `promptModal`：同一个 `#hm-modal` 露出 `#hm-modal-input`，取名类
//!   输入；页面里不再用 `window.prompt`）；
//! - [`show_info`]`(title, build, actions) -> bool`（TS `showInfoDialog`：结构化正文 + 动作按钮；没有宿主返回
//!   `false`，调用方自己降级）。
//!
//! 宿主组件 [`ToastHost`] / [`ModalHost`] / [`InfoHost`] 由主窗壳（`app::shell`）各挂一次，位置与
//! `index.html` 相同（`#app` 之后：`#main-card-pop` → `#toast-host` → `#hm-tip` → `#hm-info` → `#hm-modal`）。

mod info;
mod modal;
mod toast;

pub use info::{show_info, InfoAction, InfoBody, InfoHost};
pub use modal::{confirm, focus_active_heading, prompt, ConfirmSpec, ModalHost, PromptSpec};
// 焦点身份与不滚动的聚焦（确认框 / 卡组库 / 组卡器共用一份）
pub(crate) use modal::{confirm_content, focus_key_of, focus_quietly};
pub use toast::{toast, toast_opts, toast_with_action, ToastHost, ToastKind, ToastOpts};
