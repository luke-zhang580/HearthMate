//! IPC 返回形状（`archive/electron-ts:src/main/ipcSchema.ts` 的 `ipcOk` / `ipcErr` / … 一族）。
//!
//! 形状由契约类型定义（`hm_contract::ipc::{IpcResult, IpcApplied, IpcSavedPath, IpcOpenResult}`），
//! 这里只负责构造并序列化。
//!
//! 渲染层按 `{ ok, error }` 判定，形状**逐字段**对齐 TS——多一个字段、少一个字段
//! 都会让既有 UI 分支走错，所以每个构造器都有用例锁死序列化结果。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `ipcOk()` / `ipcErr(code)` 一族（`ipcInvalid()`、`ipcForbidden()`、`ipcSavedPath(p)` 等） | 命令直接回契约类型：`IpcResult::success()` / `IpcResult::failure(code)`、各回包类型的 `failed(code)`；序列化结果由 `hm_contract::ipc` 的用例锁死 |
//! | `ipcOkApplied(failed)` | [`ok_applied`] |
//! | `ipcOpenDirResult(found, err)` | [`open_dir_result`] |
//! | `ipcErrorCode(err)` / `ipcCaughtError(err)` | [`caught_error`] |

use hm_contract::ipc::{IpcApplied, IpcErrorCode, IpcOpenResult};

/// 设置已落盘，但部分副作用未生效（A05）。空列表与 `IpcResult::success()` 同形，避免调用方误判失败。
///
/// WASM 批 0 ①（w0-typed-b）起直接回契约类型：`set-lang` / `set-setting` 的回包是 `IpcApplied` 本身。
#[must_use]
pub fn ok_applied(failed: &[String]) -> IpcApplied {
    IpcApplied {
        ok: true,
        error: None,
        apply_errors: (!failed.is_empty()).then(|| failed.to_vec()),
        skin_issues: None,
        reason: None,
    }
}

/// `open-logs-dir` 的三态（TS `ipcOpenDirResult`）：找到即 `{ok:true}`，
/// 找不到时**不带** `error` 字段，只有真的打开失败才带。
///
/// WASM 批 0 ①（w0-typed-b）起直接回契约类型：三条打开目录命令的回包是 `IpcOpenResult` 本身。
#[must_use]
pub fn open_dir_result(found: bool, error: Option<IpcErrorCode>) -> IpcOpenResult {
    IpcOpenResult {
        ok: found,
        error: if found { None } else { error.map(String::from) },
    }
}

/// 捕获到的 I/O 错误 → 回渲染层的错误码（TS `ipcCaughtError`）：按错误类别（[`hm_core::err_kind::of_io`]，与状态页
/// 短因同一份判定）给 `notFound` / `denied` / `noSpace` / `busy`，目标是目录 / 已存在这类写不成的给 `write`，其余回
/// `fallback`。
///
/// **绝不回传原始 message**（M10）：里面常含 userData 绝对路径、临时文件名，
/// 主播模式下这些会直接出现在直播画面的 toast 里。取证靠日志文件。
#[must_use]
pub fn caught_error(e: &std::io::Error, fallback: IpcErrorCode) -> IpcErrorCode {
    use hm_core::err_kind::ErrKind;
    use std::io::ErrorKind as K;
    match hm_core::err_kind::of_io(e) {
        ErrKind::Missing => IpcErrorCode::NotFound,
        ErrKind::Perm => IpcErrorCode::Denied,
        ErrKind::Disk => IpcErrorCode::NoSpace,
        ErrKind::Busy => IpcErrorCode::Busy,
        _ if matches!(
            e.kind(),
            K::IsADirectory | K::NotADirectory | K::AlreadyExists
        ) =>
        {
            IpcErrorCode::Write
        }
        _ => fallback,
    }
}

#[cfg(test)]
mod tests {
    use hm_contract::ipc::IpcErrorCode;

    use super::{caught_error, ok_applied, open_dir_result};

    #[test]
    fn ok_applied_is_ok_shaped_when_nothing_failed() {
        let wire = |x: &hm_contract::ipc::IpcApplied| serde_json::to_string(x).expect("序列化");
        assert_eq!(wire(&ok_applied(&[])), r#"{"ok":true,"error":null}"#);
        assert_eq!(
            wire(&ok_applied(&["syncTray".to_string()])),
            r#"{"ok":true,"error":null,"applyErrors":["syncTray"]}"#
        );
    }

    #[test]
    fn open_dir_result_omits_error_when_absent() {
        let wire = |x: &hm_contract::ipc::IpcOpenResult| serde_json::to_string(x).expect("序列化");
        assert_eq!(wire(&open_dir_result(true, None)), r#"{"ok":true}"#);
        assert_eq!(wire(&open_dir_result(false, None)), r#"{"ok":false}"#);
        assert_eq!(
            wire(&open_dir_result(false, Some(IpcErrorCode::Denied))),
            r#"{"ok":false,"error":"denied"}"#
        );
        // 找到时即使给了错误码也不带（与 TS `ipcOpenDirResult` 同）
        assert_eq!(
            wire(&open_dir_result(true, Some(IpcErrorCode::Denied))),
            r#"{"ok":true}"#
        );
    }

    #[test]
    fn caught_error_maps_the_error_kind_and_never_leaks_paths() {
        use std::io::{Error, ErrorKind};
        let code = |e: Error| caught_error(&e, IpcErrorCode::Error).as_str();
        assert_eq!(code(Error::from(ErrorKind::NotFound)), "notFound");
        assert_eq!(code(Error::from(ErrorKind::PermissionDenied)), "denied");
        assert_eq!(code(Error::from(ErrorKind::StorageFull)), "noSpace");
        assert_eq!(code(Error::from(ErrorKind::IsADirectory)), "write");
        // 带路径的真实 message、像错误码的 message 一律回落 fallback
        let leaky = Error::other("failed to open C:\\Users\\me\\AppData\\Roaming\\HearthMate\\x");
        assert_eq!(
            caught_error(&leaky, IpcErrorCode::Write),
            IpcErrorCode::Write
        );
        assert_eq!(code(Error::other("deck-library-load-failed")), "error");
    }

    /// Windows 把共享冲突归 `Uncategorized`：靠错误码认出「占用」（与状态页同一份判定）。
    #[cfg(windows)]
    #[test]
    fn caught_error_reads_the_windows_sharing_violation() {
        assert_eq!(
            caught_error(&std::io::Error::from_raw_os_error(32), IpcErrorCode::Write),
            IpcErrorCode::Busy
        );
    }
}
