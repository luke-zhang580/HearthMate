use super::{
    CounterModeOverride, CounterSide, IpcErrorCode, IpcReply, SetUiModeReply, SetUiModeRequest,
    UiModeSource,
};
use crate::types::{CounterVis, SpecialCounterId, UiMode};
use serde_json::json;

/// 入参：渲染层只给 `mode` / `source` 也能读（待确认层与预览位缺省）；字面量即 camelCase。
#[test]
fn set_ui_mode_request_reads_minimal_and_full_shapes() {
    let min: SetUiModeRequest =
        serde_json::from_value(json!({ "mode": "expert", "source": "settings" })).expect("读");
    assert_eq!(min.mode, UiMode::Expert);
    assert_eq!(min.source, UiModeSource::Settings);
    assert_eq!(min.preview_done, None);
    assert!(min.pending_counter_modes.is_empty());
    let full: SetUiModeRequest = serde_json::from_value(json!({
        "mode": "normal",
        "source": "onboarding",
        "previewDone": true,
        "pendingCounterModes": [{ "id": "fatigue", "side": "opp", "vis": "never" }],
    }))
    .expect("读");
    assert_eq!(
        full.pending_counter_modes,
        vec![CounterModeOverride {
            id: SpecialCounterId::Fatigue,
            side: CounterSide::Opp,
            vis: CounterVis::Never,
        }]
    );
    assert_eq!(full.preview_done, Some(true));
    // 非法档位 / 来源读不进来（命令体回 invalid）
    assert!(serde_json::from_value::<SetUiModeRequest>(
        json!({ "mode": "all", "source": "settings" })
    )
    .is_err());
    assert!(serde_json::from_value::<SetUiModeRequest>(json!({ "mode": "normal" })).is_err());
}

/// 回包：成功形状与失败信封互不混淆（untagged 先试数据形状，信封缺 `snapshotSkipped`）。
#[test]
fn set_ui_mode_reply_is_wire_transparent() {
    let ok: IpcReply<SetUiModeReply> = IpcReply::Data(SetUiModeReply {
        ok: true,
        snapshot_skipped: false,
        apply_errors: None,
    });
    let v = serde_json::to_value(&ok).expect("序列化");
    assert_eq!(v, json!({ "ok": true, "snapshotSkipped": false }));
    assert_eq!(
        serde_json::from_value::<IpcReply<SetUiModeReply>>(v).expect("读回"),
        ok
    );
    let failed: IpcReply<SetUiModeReply> =
        serde_json::from_value(json!({ "ok": false, "error": "write" })).expect("读回");
    assert_eq!(failed, IpcReply::failed(IpcErrorCode::Write));
}
