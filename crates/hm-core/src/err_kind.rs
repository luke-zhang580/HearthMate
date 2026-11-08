//! 宿主错误的类别（[`hm_contract::types::ErrKind`]，契约在 `hm_contract::types`）：在错误源头判定，界面只按类别取短因
//! （`err.kind.<kind>`），系统给的原文只进悬停提示。
//!
//! io 错误先看 `io::ErrorKind`，判不出的再看 Windows 系统错误码：同一个失败在不同语言的 Windows 上原文各不相同，
//! 错误码不变；共享冲突（32）在标准库里没有对应的 `ErrorKind`，只能看错误码。HTTP 失败的类别在 hm-data
//! （`HttpError::err_kind`）。

use std::io;

pub use hm_contract::types::ErrKind;
use hm_contract::types::HostErrorVM;

/// io 错误 → 宿主错误：类别按 [`of_io`]，原文是 `Display`。
#[must_use]
pub fn io_error(e: &io::Error) -> HostErrorVM {
    HostErrorVM {
        kind: of_io(e),
        detail: e.to_string(),
    }
}

/// 源头判不出类别的失败（界面按原文兜底）。
#[must_use]
pub fn other(detail: impl Into<String>) -> HostErrorVM {
    HostErrorVM {
        kind: ErrKind::Other,
        detail: detail.into(),
    }
}

/// io 错误的类别。
#[must_use]
pub fn of_io(e: &io::Error) -> ErrKind {
    use io::ErrorKind as K;
    match e.kind() {
        K::NotFound => ErrKind::Missing,
        K::PermissionDenied | K::ReadOnlyFilesystem => ErrKind::Perm,
        K::StorageFull | K::QuotaExceeded => ErrKind::Disk,
        K::ResourceBusy => ErrKind::Busy,
        K::TimedOut => ErrKind::Timeout,
        K::ConnectionRefused
        | K::ConnectionReset
        | K::ConnectionAborted
        | K::NotConnected
        | K::HostUnreachable
        | K::NetworkUnreachable
        | K::NetworkDown => ErrKind::Net,
        // 错误码只按 Windows 的含义读：别的平台上同一个数是另一个 errno
        _ if cfg!(windows) => e
            .raw_os_error()
            .and_then(of_os_code)
            .unwrap_or(ErrKind::Other),
        _ => ErrKind::Other,
    }
}

/// Windows 系统错误码 → 类别；认不出的为 `None`。
#[must_use]
pub fn of_os_code(code: i32) -> Option<ErrKind> {
    Some(match code {
        // ERROR_FILE_NOT_FOUND / ERROR_PATH_NOT_FOUND
        2 | 3 => ErrKind::Missing,
        // ERROR_ACCESS_DENIED
        5 => ErrKind::Perm,
        // ERROR_SHARING_VIOLATION / ERROR_LOCK_VIOLATION
        32 | 33 => ErrKind::Busy,
        // ERROR_HANDLE_DISK_FULL / ERROR_DISK_FULL
        39 | 112 => ErrKind::Disk,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Error, ErrorKind};

    use super::{of_io, of_os_code, ErrKind};

    #[test]
    fn io_errors_map_by_kind() {
        let kind = |k: ErrorKind| of_io(&Error::from(k));
        assert_eq!(kind(ErrorKind::NotFound), ErrKind::Missing);
        assert_eq!(kind(ErrorKind::PermissionDenied), ErrKind::Perm);
        assert_eq!(kind(ErrorKind::ReadOnlyFilesystem), ErrKind::Perm);
        assert_eq!(kind(ErrorKind::StorageFull), ErrKind::Disk);
        assert_eq!(kind(ErrorKind::ResourceBusy), ErrKind::Busy);
        assert_eq!(kind(ErrorKind::TimedOut), ErrKind::Timeout);
        assert_eq!(kind(ErrorKind::ConnectionRefused), ErrKind::Net);
        assert_eq!(kind(ErrorKind::InvalidData), ErrKind::Other);
        assert_eq!(of_io(&Error::other("boom")), ErrKind::Other);
    }

    /// 标准库在 Windows 上把共享冲突 / 锁冲突归 `Uncategorized`：靠错误码认出「占用」。
    #[cfg(windows)]
    #[test]
    fn windows_sharing_violation_is_busy() {
        assert_eq!(of_io(&Error::from_raw_os_error(32)), ErrKind::Busy);
        assert_eq!(of_io(&Error::from_raw_os_error(33)), ErrKind::Busy);
        assert_eq!(of_io(&Error::from_raw_os_error(5)), ErrKind::Perm);
        assert_eq!(of_io(&Error::from_raw_os_error(112)), ErrKind::Disk);
    }

    #[test]
    fn windows_codes() {
        assert_eq!(of_os_code(2), Some(ErrKind::Missing));
        assert_eq!(of_os_code(3), Some(ErrKind::Missing));
        assert_eq!(of_os_code(5), Some(ErrKind::Perm));
        assert_eq!(of_os_code(32), Some(ErrKind::Busy));
        assert_eq!(of_os_code(112), Some(ErrKind::Disk));
        assert_eq!(of_os_code(87), None);
    }
}
