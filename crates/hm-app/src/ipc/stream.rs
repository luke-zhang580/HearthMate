//! 状态流的每窗 Channel 订阅（WASM 批 0 ②，w0-channel）：`subscribe-state-stream`。
//!
//! 渲染层（TS 桥 `tauri/api.ts` / 将来的 hm-ui）建一条 `window.__TAURI__.core.Channel`，经本命令交给宿主；
//! 之后 `i18n` / `state-shard` / `state` 三条流与 `renderer-ready` 的整份补发都写进这条 Channel
//! （帧格式见 `hm_core::ipc::STATE_STREAM_FORMAT`：1 字节流标签 + 与事件载荷逐字节相同的 JSON），
//! 这扇窗不再挂事件监听、不再 eval 事件载荷。投递与清理见 [`crate::state`] 模块头「每窗 Channel」。
//!
//! 入参是 tauri 的 `Channel`，不是本模块别处惯用的 `Option<Value>`：缺参 / 形状不对由 tauri 在进命令体
//! 之前拒掉（渲染层据此退回事件路径，不需要我们的错误码）。回包是契约类型
//! `IpcReply<StateStreamSubscribed>`：成功 `{ ok: true, format }`，未登记窗口 `forbidden`。

#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_core::ipc::{IpcReply, StateStreamSubscribed, STATE_STREAM_FORMAT};
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, Window};

use crate::context::AppContext;

/// 通道 `subscribe-state-stream`：登记本窗口的状态流 Channel（同一扇窗再订阅即替换旧的）。
///
/// 渲染层的顺序与事件路径相同：先订阅 → `get-state` → `renderer-ready`（整份补发走这条 Channel）。
#[tauri::command]
pub async fn subscribe_state_stream(
    app: AppHandle,
    window: Window,
    on_frame: Channel<InvokeResponseBody>,
) -> Result<IpcReply<StateStreamSubscribed>, ()> {
    crate::ipc::blocking_reply(app, move |app| {
        subscribe_state_stream_blocking(&app, window.label(), on_frame)
    })
    .await
}

fn subscribe_state_stream_blocking(
    app: &AppHandle,
    label: &str,
    on_frame: Channel<InvokeResponseBody>,
) -> IpcReply<StateStreamSubscribed> {
    if let Some(denied) = crate::ipc::deny_reply(label, "subscribe-state-stream") {
        return IpcReply::Failed(denied);
    }
    let ctx = app.state::<AppContext>();
    let replaced = ctx.frame_channels().subscribe(label, on_frame);
    // 订阅表的守卫已放：同一扇窗的旧 Channel（上一页）在锁外析构
    drop(replaced);
    tracing::info!("[broadcast] 窗口 {label} 改经 Channel 收状态流");
    IpcReply::Data(StateStreamSubscribed {
        ok: true,
        format: STATE_STREAM_FORMAT,
    })
}
