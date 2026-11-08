//! 状态流的每窗 Channel 订阅（WASM 批 0 ②，w0-channel）：`subscribe-state-stream`。
//!
//! 渲染层（hm-ui 的 `bridge`）建一条 `window.__TAURI__.core.Channel`，经本命令交给宿主；
//! 之后 `i18n` / `state-shard` / `state` 三条流与 `renderer-ready` 的整份补发都写进这条 Channel
//! （帧格式见 `hm_contract::ipc::STATE_STREAM_FORMAT`：1 字节流标签 + 与事件载荷逐字节相同的 JSON），
//! 这扇窗不再挂事件监听、不再 eval 事件载荷。投递与清理见 [`crate::state`] 模块头「每窗 Channel」。
//!
//! 入参是 tauri 的 `Channel`，不是本模块别处惯用的 `Option<Value>`：缺参 / 形状不对由 tauri 在进命令体
//! 之前拒掉（渲染层据此退回事件路径，不需要我们的错误码）。回包是契约类型
//! `IpcReply<StateStreamSubscribed>`：成功 `{ ok: true, format }`，未登记窗口 `forbidden`。
//!
//! 可选入参 `audience`（照惯例是 `Option<Value>`，形状不对不拒、按没声明处理）：hm-ui 主窗包声明
//! `hm_contract::ipc::STATE_STREAM_AUDIENCE_MAIN`，这条订阅只收主窗投影的顶层键（[`crate::state::FrameAudience::of_subscription`]）；
//! 悬浮层包（独立面板同包）不传，受众按窗口 label 定。

#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_contract::ipc::{
    commands, IpcErrorCode, IpcReply, IpcResult, StateStreamSubscribed, STATE_STREAM_FORMAT,
};
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, Window};

use crate::context::AppContext;
use crate::state::{FrameAudience, StreamAck};

/// 通道 `subscribe-state-stream`：登记本窗口的状态流 Channel（同一扇窗再订阅即替换旧的）。
///
/// 渲染层的顺序与事件路径相同：先订阅 → `get-state` → `renderer-ready`（整份补发走这条 Channel）。
/// `audience` 是订阅方声明的受众（见模块头；缺省按窗口 label）。
#[tauri::command]
pub async fn subscribe_state_stream(
    app: AppHandle,
    window: Window,
    on_frame: Channel<InvokeResponseBody>,
    audience: Option<Value>,
) -> Result<IpcReply<StateStreamSubscribed>, ()> {
    crate::ipc::blocking(app, move |app| {
        subscribe_state_stream_blocking(&app, window.label(), on_frame, audience.as_ref())
    })
    .await
}

fn subscribe_state_stream_blocking(
    app: &AppHandle,
    label: &str,
    on_frame: Channel<InvokeResponseBody>,
    audience: Option<&Value>,
) -> IpcReply<StateStreamSubscribed> {
    if let Some(denied) = crate::ipc::deny_reply(label, "subscribe-state-stream") {
        return IpcReply::Failed(denied);
    }
    let audience = FrameAudience::of_subscription(label, audience);
    let ctx = app.state::<AppContext>();
    let (sub, replaced) = ctx
        .frame_channels()
        .subscribe_tracked(label, audience, on_frame);
    // 订阅表的守卫已放：同一扇窗的旧 Channel（上一页）在锁外析构
    drop(replaced);
    tracing::info!(
        "[broadcast] 窗口 {label} 改经 Channel 收状态流（受众 {audience:?}，代次 {sub}）"
    );
    IpcReply::Data(StateStreamSubscribed {
        ok: true,
        format: STATE_STREAM_FORMAT,
        sub,
    })
}

/// 通道 `state-stream-ack`（审阅 A08）：渲染层确认这条订阅上累计已应用的消息条数（契约见
/// `hm_contract::ipc::STATE_STREAM_MAX_UNACKED` 一带的说明）。
///
/// 入参 `sub`（订阅回包里的代次）/ `received`（累计已应用条数），照惯例是 `Option<Value>`、在命令体里取非负整数；
/// 可选 `resync`（审阅 A08 复核）：缺省 / `null` 即 `false`，`true` 表示渲染层丢弃过字典 / 分片帧、请求整份重发
/// （宿主先按常规处理 `received`，再对这条订阅置 `need_resync`；同一订阅每 2 s 至多受理一次，降级的窗口不受理，
/// 多余的只记 debug），不是布尔即 `invalid`。身份取调用窗口的 label，不看载荷。回包 `IpcResult`：接受 `{ ok: true }`；
/// 形状不对 `invalid`；旧代 `staleSub`；越界 `outOfRange`；这扇窗没有订阅 `notSubscribed`（都不是故障，只记
/// debug）。需要整份重发时（停写恢复 / resync / 上一份确认完后的合并待发），在订阅表锁外定向整份重发
/// （`app::push_renderer_ready`：字典 → 全部分片 → 热帧）；每条订阅至多一份未确认完的整份重发。
#[tauri::command]
pub async fn state_stream_ack(
    app: AppHandle,
    window: Window,
    sub: Option<Value>,
    received: Option<Value>,
    resync: Option<Value>,
) -> Result<IpcResult, ()> {
    crate::ipc::blocking(app, move |app| {
        state_stream_ack_blocking(
            &app,
            window.label(),
            sub.as_ref(),
            received.as_ref(),
            resync.as_ref(),
        )
    })
    .await
}

/// `state-stream-ack` 的可选入参 `resync`：缺省 / `null` 即 `false`；布尔照收；其余形状交回 `None`（`invalid`）。
fn resync_flag(resync: Option<&Value>) -> Option<bool> {
    match resync {
        None | Some(Value::Null) => Some(false),
        Some(v) => v.as_bool(),
    }
}

fn state_stream_ack_blocking(
    app: &AppHandle,
    label: &str,
    sub: Option<&Value>,
    received: Option<&Value>,
    resync: Option<&Value>,
) -> IpcResult {
    if let Some(denied) = crate::ipc::deny_reply(label, commands::STATE_STREAM_ACK) {
        return denied;
    }
    let (Some(sub), Some(received), Some(resync)) = (
        sub.and_then(Value::as_u64),
        received.and_then(Value::as_u64),
        resync_flag(resync),
    ) else {
        tracing::debug!("[broadcast] 窗口 {label} 的状态流确认形状不对，忽略");
        return IpcResult::failure(IpcErrorCode::Invalid);
    };
    if resync {
        tracing::debug!(
            "[broadcast] 窗口 {label} 的渲染层丢弃过字典 / 分片帧，请求整份重发（sub={sub} received={received}）"
        );
    }
    let ctx = app.state::<AppContext>();
    let outcome =
        ctx.frame_channels()
            .ack_with(label, sub, received, resync, std::time::Instant::now());
    // 订阅表的守卫已放：整份重发要先建帧（取存储锁 / 广播锁），不能在订阅表锁里做
    match outcome {
        StreamAck::Accepted { resync: replay } => {
            if replay {
                tracing::info!("[broadcast] 窗口 {label}：定向整份重发状态流");
                crate::app::push_renderer_ready(app, &ctx, label);
            }
            IpcResult::success()
        }
        rejected => {
            tracing::debug!(
                "[broadcast] 窗口 {label} 的状态流确认被拒（{rejected:?}，sub={sub} received={received}）"
            );
            IpcResult::failure(match rejected {
                StreamAck::StaleSub => IpcErrorCode::StaleSub,
                StreamAck::OutOfRange => IpcErrorCode::OutOfRange,
                _ => IpcErrorCode::NotSubscribed,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    /// `resync` 入参（审阅 A08 复核）：缺省 / null 即 false，布尔照收，其余形状交回 None（命令回 invalid）。
    #[test]
    fn resync_flag_defaults_to_false_and_rejects_non_bool_a08r2() {
        assert_eq!(super::resync_flag(None), Some(false));
        assert_eq!(super::resync_flag(Some(&json!(null))), Some(false));
        assert_eq!(super::resync_flag(Some(&json!(false))), Some(false));
        assert_eq!(super::resync_flag(Some(&json!(true))), Some(true));
        assert_eq!(super::resync_flag(Some(&json!(1))), None);
        assert_eq!(super::resync_flag(Some(&json!("true"))), None);
    }
}
