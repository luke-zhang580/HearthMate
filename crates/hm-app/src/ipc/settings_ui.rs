//! 设置页宿主元数据（WASM 批 3，M-08）：`get-settings-ui-schema`。
//!
//! 回包是契约类型 `IpcReply<SettingsUiSchema>`（`hm_core::settings_ui`）：成功即整张设置页的行 / 控件 /
//! 依赖规则 / 普通模式排布（[`crate::settings::ui_schema::settings_ui_schema`]），未登记窗口 `forbidden`。
//!
//! 为什么是一条命令而不是随 settings 分片下发：元数据是**静态**的（只随构建变），设置页打开时取一次即可；
//! 塞进 settings 分片会让每次设置写回都多带约 25 KB 的不变内容，塞进帧更不值。只有主窗有设置页，
//! 故 `MAIN_ONLY`。值的读写照旧走 settings 分片 + `set-setting` / `set-lang` / `set-ui-mode`。

#![expect(
    clippy::result_unit_err,
    reason = "IPC 约定：命令体失败已在函数内记日志并回错误帧，Result<_, ()> 只作短路信号"
)]
use hm_core::ipc::IpcReply;
use hm_core::settings_ui::SettingsUiSchema;
use tauri::Window;

/// 通道 `get-settings-ui-schema`：设置页的宿主元数据（只读、不碰锁，不进阻塞线程池）。
#[tauri::command]
pub async fn get_settings_ui_schema(window: Window) -> Result<IpcReply<SettingsUiSchema>, ()> {
    Ok(settings_ui_schema_reply(window.label()))
}

/// 命令体：ACL 自查 + 构建回包（纯函数，单测直接调）。
#[must_use]
pub fn settings_ui_schema_reply(label: &str) -> IpcReply<SettingsUiSchema> {
    if let Some(denied) = crate::ipc::deny_reply(label, "get-settings-ui-schema") {
        return IpcReply::Failed(denied);
    }
    IpcReply::Data(crate::settings::ui_schema::settings_ui_schema())
}

#[cfg(test)]
mod tests {
    use super::settings_ui_schema_reply;
    use hm_core::ipc::IpcReply;
    use serde_json::json;

    /// 只有主窗拿得到；悬浮层 / 独立面板 / 未登记窗口回 `forbidden` 信封。
    #[test]
    fn only_the_main_window_gets_the_schema() {
        assert!(matches!(
            settings_ui_schema_reply("main"),
            IpcReply::Data(_)
        ));
        for label in ["overlay", "panel-deck", "devtools"] {
            let reply = serde_json::to_value(settings_ui_schema_reply(label)).expect("序列化");
            assert_eq!(
                reply,
                json!({ "ok": false, "error": "forbidden" }),
                "{label}"
            );
        }
    }

    /// 成功回包是数据形状本身（untagged，不套信封），hm-ui 直接按 `SettingsUiSchema` 读回。
    #[test]
    fn data_reply_is_the_bare_schema() {
        let wire = serde_json::to_value(settings_ui_schema_reply("main")).expect("序列化");
        assert!(wire.get("ok").is_none(), "成功回包不该带 ok 信封");
        for key in ["groups", "rows", "depRules", "normalOrder"] {
            assert!(wire.get(key).is_some(), "缺 {key}");
        }
        let back: IpcReply<hm_core::settings_ui::SettingsUiSchema> =
            serde_json::from_value(wire).expect("读回");
        assert_eq!(
            back,
            IpcReply::Data(crate::settings::ui_schema::settings_ui_schema())
        );
    }
}
