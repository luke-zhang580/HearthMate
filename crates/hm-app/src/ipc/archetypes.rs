//! WP-4A 的两条通道（主窗独占）：
//!
//! | 通道 | 入参 | 返回 |
//! | --- | --- | --- |
//! | `get-archetype-matrix` | `query`（同 `get-match-summary`：十项筛选 + `includeArchived`） | **裸** `ArchetypeMatrix`（契约 `hm_contract::ipc`，`IpcReply<ArchetypeMatrix>`） |
//! | `refresh-archetypes` | `payload`：`{ action: "draft" }` / `{ action: "apply", draftId }` / `{ action: "revert" }` | `ArchetypeRefreshReply`（报告 / 已写入 / 已撤销 / 失败信封） |
//!
//! `refresh-archetypes` 的三步见 `crate::stores` 的 `archetype_ops`：生成草稿与差异报告（**不改原型库**，
//! 云统计关着时 `cloudDisabled`、不出网）→ 用户在界面上看过报告后确认才写入 → 可撤销。
//! 出网与读写文件都在阻塞线程池里跑（[`crate::ipc::blocking`]）。

// 同 data.rs：Tauri 异步命令的 `Result<_, ()>` 只是类型学噪声，失败一律走 `{ok:false,error}`。
// IR2-A-04：这两条命令的回包已类型化（`IpcReply<ArchetypeMatrix>` / `ArchetypeRefreshReply`）。
#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_contract::ipc::{ArchetypeMatrix, ArchetypeRefreshReply, IpcErrorCode, IpcReply};
use hm_domain::ipc_validate as validate;
use serde_json::Value;
use tauri::{AppHandle, Manager as _, Window};

use crate::context::AppContext;

/// `refresh-archetypes` 的动作。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RefreshAction {
    /// 拉云端生成草稿与差异报告（缺省）。
    Draft,
    /// 确认写入（必须带草稿摘要）。
    Apply(String),
    /// 撤销应用内刷新。
    Revert,
}

/// `refresh-archetypes` 的入参校验：非对象 / 缺 `action` 按 `draft`；`apply` 缺 `draftId`（或不是
/// 十六进制串）判非法（`None`）；未知动作非法。
#[must_use]
pub fn parse_refresh_archetypes_payload(raw: Option<&Value>) -> Option<RefreshAction> {
    let obj = raw.and_then(Value::as_object);
    let action = obj
        .and_then(|o| o.get("action"))
        .and_then(Value::as_str)
        .unwrap_or("draft");
    match action {
        "draft" => Some(RefreshAction::Draft),
        "revert" => Some(RefreshAction::Revert),
        "apply" => {
            let id = validate::bounded_string(obj.and_then(|o| o.get("draftId")), 64);
            (!id.is_empty() && id.bytes().all(|b| b.is_ascii_hexdigit()))
                .then_some(RefreshAction::Apply(id))
        }
        _ => None,
    }
}

/// 通道 `get-archetype-matrix`（**裸对象**，无信封；越权时是 `forbidden` 信封）。
#[tauri::command]
pub async fn get_archetype_matrix(
    app: AppHandle,
    window: Window,
    query: Option<Value>,
) -> Result<IpcReply<ArchetypeMatrix>, ()> {
    crate::ipc::blocking(app, move |app| {
        if let Some(denied) = crate::ipc::deny_reply(window.label(), "get-archetype-matrix") {
            return IpcReply::Failed(denied);
        }
        let ctx = app.state::<AppContext>();
        let filter = crate::ipc::data::filter_of(&validate::parse_match_filter(query.as_ref()));
        let include_archived = validate::parse_include_archived(query.as_ref());
        let lang = ctx.read_settings(|c| c.i18n.lang().to_string());
        IpcReply::Data(
            ctx.stores()
                .archetype_matrix(&filter, include_archived, &lang),
        )
    })
    .await
}

/// 通道 `refresh-archetypes`。
#[tauri::command]
pub async fn refresh_archetypes(
    app: AppHandle,
    window: Window,
    payload: Option<Value>,
) -> Result<ArchetypeRefreshReply, ()> {
    crate::ipc::blocking(app, move |app| {
        if let Some(denied) = crate::ipc::deny_reply(window.label(), "refresh-archetypes") {
            return ArchetypeRefreshReply::Failed(denied);
        }
        let Some(action) = parse_refresh_archetypes_payload(payload.as_ref()) else {
            return ArchetypeRefreshReply::failed(IpcErrorCode::Invalid);
        };
        let ctx = app.state::<AppContext>();
        let stores = ctx.stores();
        match action {
            RefreshAction::Draft => {
                crate::stores::refresh_archetypes_draft(&stores, hm_data::clock::system_now_ms())
            }
            RefreshAction::Apply(id) => {
                let out = crate::stores::apply_archetypes_draft(&stores, &id);
                if out.is_ok() {
                    // 新原型可能判得出以前「未识别」的历史战绩：再回填一轮（只补缺）
                    crate::stores::spawn_archetype_backfill(std::sync::Arc::clone(&stores));
                }
                out
            }
            RefreshAction::Revert => crate::stores::revert_archetypes(&stores),
        }
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::{parse_refresh_archetypes_payload, RefreshAction};
    use serde_json::json;

    #[test]
    fn refresh_payload_is_validated() {
        assert_eq!(
            parse_refresh_archetypes_payload(None),
            Some(RefreshAction::Draft)
        );
        assert_eq!(
            parse_refresh_archetypes_payload(Some(&json!({ "action": "draft" }))),
            Some(RefreshAction::Draft)
        );
        assert_eq!(
            parse_refresh_archetypes_payload(Some(&json!({ "action": "revert" }))),
            Some(RefreshAction::Revert)
        );
        assert_eq!(
            parse_refresh_archetypes_payload(Some(
                &json!({ "action": "apply", "draftId": "0123abcd" })
            )),
            Some(RefreshAction::Apply("0123abcd".into()))
        );
        for bad in [
            json!({ "action": "apply" }),
            json!({ "action": "apply", "draftId": "" }),
            json!({ "action": "apply", "draftId": "../../x" }),
            json!({ "action": "apply", "draftId": 7 }),
            json!({ "action": "delete-everything" }),
        ] {
            assert_eq!(parse_refresh_archetypes_payload(Some(&bad)), None, "{bad}");
        }
    }
}
