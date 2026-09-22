//! IPC 返回形状（`archive/electron-ts:src/main/ipcSchema.ts` 的 `ipcOk` / `ipcErr` / … 一族）。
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

use serde_json::{json, Value};

/// `{ ok: true, error: null }`
#[must_use]
pub fn ok() -> Value {
    json!({ "ok": true, "error": null })
}

/// `{ ok: false, error: <code> }`
#[must_use]
pub fn err(code: &str) -> Value {
    json!({ "ok": false, "error": code })
}

/// 设置已落盘，但部分副作用未生效（A05）。空列表与 [`ok`] 同形，避免调用方误判失败。
#[must_use]
pub fn ok_applied(failed: &[String]) -> Value {
    if failed.is_empty() {
        return ok();
    }
    json!({ "ok": true, "error": null, "applyErrors": failed })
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
    json!({ "ok": true, "path": file })
}

/// `{ ok: <flag>, error: null }`
#[must_use]
pub fn ok_flag(flag: bool) -> Value {
    json!({ "ok": flag, "error": null })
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
        Some(e) => json!({ "ok": false, "error": e }),
        None => json!({ "ok": true, "error": null }),
    }
}

/// `open-logs-dir` 的三态（TS `ipcOpenDirResult`）：找到即 `{ok:true}`，
/// 找不到时**不带** `error` 字段，只有真的打开失败才带。
#[must_use]
pub fn open_dir_result(found: bool, error: Option<&str>) -> Value {
    if found {
        return json!({ "ok": true });
    }
    match error {
        Some(e) => json!({ "ok": false, "error": e }),
        None => json!({ "ok": false }),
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
        assert_eq!(ok_applied(&[]), ok());
        assert_eq!(
            ok_applied(&["syncTray".to_string()]),
            json!({"ok": true, "error": null, "applyErrors": ["syncTray"]})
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
        assert_eq!(open_dir_result(true, None), json!({"ok": true}));
        assert_eq!(open_dir_result(false, None), json!({"ok": false}));
        assert_eq!(
            open_dir_result(false, Some("denied")),
            json!({"ok": false, "error": "denied"})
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
