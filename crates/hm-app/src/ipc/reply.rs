//! IPC 返回形状（`archive/electron-ts:src/main/ipcSchema.ts` 的 `ipcOk` / `ipcErr` / … 一族）。
//!
//! D-1 / S7 起形状由契约类型定义（`hm_core::ipc::{IpcResult, IpcApplied, IpcSavedPath, IpcOpenResult}`），
//! 这里只负责构造并序列化；TS 侧的同名类型从它们生成（`src/shared/contract/ipc.ts`）。
//!
//! 渲染层按 `{ ok, error }` 判定，形状**逐字段**对齐 TS——多一个字段、少一个字段
//! 都会让既有 UI 分支走错，所以每个构造器都有用例锁死序列化结果。
//!
//! | TS | Rust |
//! | --- | --- |
//! | `ipcOk()` | [`ok`] |
//! | `ipcOkApplied(failed)` | [`ok_applied`] |
//! | `ipcErr(code)` | [`err`] |
//! | `ipcInvalid()` / `ipcNotFound()` / `ipcUnavailable()` / `ipcWrite()` / `ipcBadCode()` / `ipcNoDeck()` / `ipcBadData()` | [`invalid`] / [`not_found`] / [`unavailable`] / [`fn@write`] / [`bad_code`] / [`no_deck`] / [`bad_data`] |
//! | `ipcForbidden()` | [`forbidden`] |
//! | `ipcCanceled()` | [`canceled`] |
//! | `ipcSavedPath(p)` | [`saved_path`] |
//! | `ipcOkFlag(b)` | [`ok_flag`] |
//! | `ipcOkOrNotFound(x)` | [`ok_or_not_found`] |
//! | `ipcImportResult(err)` | [`import_result`] |
//! | `ipcOpenDirResult(found, err)` | [`open_dir_result`] |
//! | `ipcErrorCode(err)` / `ipcCaughtError(err)` | [`caught_error`] |

use hm_core::ipc::{IpcApplied, IpcOpenResult, IpcResult, IpcSavedPath};
use serde::Serialize;
use serde_json::Value;

/// 契约类型 → 线上 JSON（D-1 / S7：返回形状由 `hm_core::ipc` 的类型定义，TS 从它生成）。
///
/// 这些类型只有 `bool` / `String` / `Option` 字段，序列化不会失败；万一失败回 `null`
/// 而不是 panic（命令线程里 panic 会把整条 IPC 变成 Tauri 的英文异常）。
fn to_json<T: Serialize>(reply: &T) -> Value {
    serde_json::to_value(reply).unwrap_or(Value::Null)
}

/// `{ ok: true, error: null }`
#[must_use]
pub fn ok() -> Value {
    to_json(&IpcResult::success())
}

/// `{ ok: false, error: <code> }`
#[must_use]
pub fn err(code: &str) -> Value {
    to_json(&IpcResult::failure(code))
}

/// 设置已落盘，但部分副作用未生效（A05）。空列表与 [`ok`] 同形，避免调用方误判失败。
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

#[must_use]
pub fn invalid() -> Value {
    err("invalid")
}

#[must_use]
pub fn not_found() -> Value {
    err("notfound")
}

#[must_use]
pub fn unavailable() -> Value {
    err("unavailable")
}

#[must_use]
pub fn write() -> Value {
    err("write")
}

#[must_use]
pub fn bad_code() -> Value {
    err("badcode")
}

#[must_use]
pub fn no_deck() -> Value {
    err("nodeck")
}

/// `{ ok: false, error: 'baddata' }`
#[must_use]
pub fn bad_data() -> Value {
    err("baddata")
}

/// 未授权 sender 的统一错误（fail-close）。
#[must_use]
pub fn forbidden() -> Value {
    err("forbidden")
}

/// `{ ok: false, error: 'cancel' }`（用户在文件对话框点了取消）
#[must_use]
pub fn canceled() -> Value {
    err("cancel")
}

/// `{ ok: true, path: <file> }`
#[must_use]
pub fn saved_path(file: &str) -> Value {
    to_json(&IpcSavedPath {
        ok: true,
        path: Some(file.to_string()),
        error: None,
    })
}

/// `{ ok: <flag>, error: null }`
#[must_use]
pub fn ok_flag(flag: bool) -> Value {
    to_json(&IpcResult::flag(flag))
}

#[must_use]
pub fn ok_or_not_found(updated: bool) -> Value {
    if updated {
        ok()
    } else {
        not_found()
    }
}

/// 导入类 IPC：有错误串则失败，否则成功（`error` 字段原样回传）。
#[must_use]
pub fn import_result(error: Option<&str>) -> Value {
    match error {
        Some(e) => err(e),
        None => ok(),
    }
}

/// `open-logs-dir` 的三态（TS `ipcOpenDirResult`）：找到即 `{ok:true}`，
/// 找不到时**不带** `error` 字段，只有真的打开失败才带。
///
/// WASM 批 0 ①（w0-typed-b）起直接回契约类型：三条打开目录命令的回包是 `IpcOpenResult` 本身。
#[must_use]
pub fn open_dir_result(found: bool, error: Option<&str>) -> IpcOpenResult {
    IpcOpenResult {
        ok: found,
        error: if found {
            None
        } else {
            error.map(str::to_owned)
        },
    }
}

/// errno → 面向渲染层的稳定错误码（TS `IPC_ERRNO_CODES`）。
fn errno_code(kind: std::io::ErrorKind) -> Option<&'static str> {
    use std::io::ErrorKind as K;
    Some(match kind {
        K::NotFound => "notfound",
        K::PermissionDenied | K::ReadOnlyFilesystem => "denied",
        K::StorageFull | K::QuotaExceeded => "nospace",
        K::ResourceBusy => "busy",
        K::IsADirectory | K::NotADirectory | K::AlreadyExists => "write",
        _ => return None,
    })
}

/// 主进程自定义的语义标识（如 `deck-library-load-failed`）本身就是码，原样回传。
///
/// 判据是「kebab-case 单词」——真实的 I/O message 带空格 / 冒号 / 路径分隔符，一律不匹配。
fn looks_like_error_code(message: &str) -> bool {
    if message.is_empty() || message.len() > 64 {
        return false;
    }
    let mut prev_dash = true; // 首字符不能是 '-'
    for (i, b) in message.bytes().enumerate() {
        match b {
            b'a'..=b'z' => prev_dash = false,
            b'0'..=b'9' if i > 0 => prev_dash = false,
            b'-' if !prev_dash => prev_dash = true,
            _ => return false,
        }
    }
    !prev_dash
}

/// 捕获到的异常 → 回渲染层的错误码（TS `ipcCaughtError`）。
///
/// **绝不回传原始 message**（M10）：里面常含 userData 绝对路径、临时文件名，
/// 主播模式下这些会直接出现在直播画面的 toast 里。取证靠日志文件。
#[must_use]
pub fn caught_error(e: &std::io::Error, fallback: &str) -> String {
    if let Some(code) = errno_code(e.kind()) {
        return code.to_string();
    }
    let message = e.to_string();
    let message = message.trim();
    if looks_like_error_code(message) {
        return message.to_string();
    }
    fallback.to_string()
}

#[cfg(test)]
mod tests {
    use super::{
        bad_code, bad_data, canceled, caught_error, err, forbidden, import_result, invalid,
        looks_like_error_code, no_deck, not_found, ok, ok_applied, ok_flag, ok_or_not_found,
        open_dir_result, saved_path, unavailable, write,
    };
    use serde_json::json;

    /// 序列化形状逐字段锁死：渲染层的分支全靠这两个字段。
    #[test]
    fn shapes_match_ts_exactly() {
        assert_eq!(ok(), json!({"ok": true, "error": null}));
        assert_eq!(err("x"), json!({"ok": false, "error": "x"}));
        assert_eq!(invalid(), json!({"ok": false, "error": "invalid"}));
        assert_eq!(not_found(), json!({"ok": false, "error": "notfound"}));
        assert_eq!(unavailable(), json!({"ok": false, "error": "unavailable"}));
        assert_eq!(write(), json!({"ok": false, "error": "write"}));
        assert_eq!(bad_code(), json!({"ok": false, "error": "badcode"}));
        assert_eq!(no_deck(), json!({"ok": false, "error": "nodeck"}));
        assert_eq!(bad_data(), json!({"ok": false, "error": "baddata"}));
        assert_eq!(forbidden(), json!({"ok": false, "error": "forbidden"}));
        assert_eq!(canceled(), json!({"ok": false, "error": "cancel"}));
        assert_eq!(
            saved_path("/tmp/a.csv"),
            json!({"ok": true, "path": "/tmp/a.csv"})
        );
        assert_eq!(ok_flag(false), json!({"ok": false, "error": null}));
        assert_eq!(ok_or_not_found(false), not_found());
        assert_eq!(ok_or_not_found(true), ok());
    }

    #[test]
    fn ok_applied_is_ok_shaped_when_nothing_failed() {
        let wire = |x: &hm_core::ipc::IpcApplied| serde_json::to_string(x).expect("序列化");
        assert_eq!(
            wire(&ok_applied(&[])),
            serde_json::to_string(&ok()).expect("序列化")
        );
        assert_eq!(
            wire(&ok_applied(&["syncTray".to_string()])),
            r#"{"ok":true,"error":null,"applyErrors":["syncTray"]}"#
        );
    }

    #[test]
    fn import_result_passes_error_through() {
        assert_eq!(import_result(None), json!({"ok": true, "error": null}));
        assert_eq!(
            import_result(Some("badcode")),
            json!({"ok": false, "error": "badcode"})
        );
    }

    #[test]
    fn open_dir_result_omits_error_when_absent() {
        let wire = |x: &hm_core::ipc::IpcOpenResult| serde_json::to_string(x).expect("序列化");
        assert_eq!(wire(&open_dir_result(true, None)), r#"{"ok":true}"#);
        assert_eq!(wire(&open_dir_result(false, None)), r#"{"ok":false}"#);
        assert_eq!(
            wire(&open_dir_result(false, Some("denied"))),
            r#"{"ok":false,"error":"denied"}"#
        );
        // 找到时即使给了错误串也不带（与 TS `ipcOpenDirResult` 同）
        assert_eq!(
            wire(&open_dir_result(true, Some("denied"))),
            r#"{"ok":true}"#
        );
    }

    #[test]
    fn caught_error_maps_errno_and_never_leaks_paths() {
        use std::io::{Error, ErrorKind};
        assert_eq!(
            caught_error(&Error::from(ErrorKind::NotFound), "error"),
            "notfound"
        );
        assert_eq!(
            caught_error(&Error::from(ErrorKind::PermissionDenied), "error"),
            "denied"
        );
        // 带路径的真实 message 一律回落 fallback
        let leaky = Error::other("failed to open C:\\Users\\me\\AppData\\Roaming\\HearthMate\\x");
        assert_eq!(caught_error(&leaky, "write"), "write");
        // 我们自己的语义码原样回传
        let semantic = Error::other("deck-library-load-failed");
        assert_eq!(caught_error(&semantic, "error"), "deck-library-load-failed");
    }

    #[test]
    fn error_code_shape_rejects_messages() {
        assert!(looks_like_error_code("notfound"));
        assert!(looks_like_error_code("deck-library-load-failed"));
        assert!(looks_like_error_code("a1-b2"));
        assert!(!looks_like_error_code(""));
        assert!(!looks_like_error_code("-lead"));
        assert!(!looks_like_error_code("trail-"));
        assert!(!looks_like_error_code("1start"));
        assert!(!looks_like_error_code("has space"));
        assert!(!looks_like_error_code("C:\\path"));
        assert!(!looks_like_error_code("UPPER"));
        assert!(!looks_like_error_code(&"a".repeat(65)));
    }
}
