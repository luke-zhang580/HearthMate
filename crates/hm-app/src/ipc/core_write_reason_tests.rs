use super::{applied_failure, write_failure_reason};
use crate::settings::SettingsError;
use hm_contract::ipc::IpcErrorCode;

/// 设置没写成时回包带短因——本次会话拒写与落盘 IO 错误各有一句（渲染层拼进「设置保存失败：…」），
/// 错误码仍是 `write`；没有短因的失败（越权 / 入参不对）与改前同字节。
#[test]
fn write_failure_reason_names_the_cause() {
    use hm_contract::types::{ErrKind, HostErrorVM};
    let key = |e: SettingsError| write_failure_reason(&e).key;
    let write = |kind: ErrKind, detail: &str| {
        SettingsError::Write(HostErrorVM {
            kind,
            detail: detail.into(),
        })
    };
    assert_eq!(
        key(SettingsError::LoadFailed).as_deref(),
        Some("err.kind.readOnly")
    );
    assert_eq!(
        key(write(ErrKind::Perm, "拒绝访问。 (os error 5)")).as_deref(),
        Some("err.kind.perm")
    );
    assert_eq!(
        key(write(ErrKind::Disk, "磁盘空间不足。 (os error 112)")).as_deref(),
        Some("err.kind.disk")
    );
    assert_eq!(
        key(SettingsError::other("凭据管理器不可用")).as_deref(),
        None,
        "判不出类别的按原文兜底（不像系统错误串就照写）"
    );
    let mut failed = applied_failure(IpcErrorCode::Write);
    failed.reason = Some(Box::new(write_failure_reason(&SettingsError::LoadFailed)));
    assert_eq!(
        serde_json::to_string(&failed).expect("编码"),
        r#"{"ok":false,"error":"write","reason":{"key":"err.kind.readOnly"}}"#
    );
    assert_eq!(
        serde_json::to_string(&applied_failure(IpcErrorCode::Invalid)).expect("编码"),
        r#"{"ok":false,"error":"invalid"}"#
    );
}
