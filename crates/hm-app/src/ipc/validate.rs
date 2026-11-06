//! 入参校验器（`archive/electron-ts:src/main/ipcSchema.ts` 的 `parse*` 一族）：本体已下沉到
//! [`hm_domain::ipc_validate`]（WP-2C W3 / P3-3，外审 A1 / A2），这里是垫片——
//! `pub use hm_domain::ipc_validate::*;` 让 `crate::ipc::validate::…` 调用路径不变。
//!
//! 留在 hm-app 的只有碰宿主的部分：
//! - [`parse_meta_decks_query`]：调 `hm_data::cloud::meta_decks::normalize_meta_format`（hm-domain 不依赖 hm-data）；
//! - [`parse_payload`]：按契约类型严格读入参，读不进时记日志（hm-domain 不依赖 tracing）。
//!
//! 卡面外联限流（`RateLimiter` 本体在 [`crate::renderer_log_gate`]，缺省窗口是下沉后的
//! [`CARD_DETAILS_FETCH_WINDOW_MS`] / [`CARD_DETAILS_FETCH_MAX`]）由 [`crate::card_art::CardArtLimiter`] 自己装配。

pub use hm_domain::ipc_validate::*;

use serde::de::DeserializeOwned;
use serde_json::Value;

/// 按契约类型严格读通道入参：缺参或形状不对回 `None`（命令体回 `invalid`），并记一条 warn——渲染层只拿得到
/// `invalid`，契约字段改名之类的漂移只能靠这条日志里 serde 的原因定位。
pub(crate) fn parse_payload<T: DeserializeOwned>(
    channel: &str,
    payload: Option<&Value>,
) -> Option<T> {
    let Some(raw) = payload else {
        tracing::warn!("[ipc] {channel} 缺少入参");
        return None;
    };
    T::deserialize(raw)
        .map_err(|e| tracing::warn!("[ipc] {channel} 的入参不合契约：{e}"))
        .ok()
}

/// `get-meta-decks` 入参（WP-4E）：`{ format }` 只认 `standard` / `wild`，缺省或其它一律 `standard`。
#[must_use]
pub fn parse_meta_decks_query(raw: Option<&Value>) -> String {
    let format = raw
        .and_then(Value::as_object)
        .and_then(|o| o.get("format"))
        .and_then(Value::as_str);
    hm_data::cloud::meta_decks::normalize_meta_format(format).to_string()
}
