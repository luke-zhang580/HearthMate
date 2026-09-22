//! EN-07：日志与 panic hook 在 `run()` 最前装、不依赖 `AppHandle`。
//!
//! 单独成一个测试二进制：`init_logging_once` 会设全局 `tracing` subscriber 与 panic hook，
//! 放进 lib 单测会让其它用例的日志与 panic 也流进来。

use std::sync::Arc;

#[test]
fn early_logging_is_idempotent_and_catches_panics() {
    let dir = tempfile::tempdir().expect("临时目录");
    let logs = dir.path().join("logs");
    let first = hm_app::logging::init_logging_once(Some(logs.clone())).expect("文件日志");
    // boot() 再调一次（带另一处目录）拿回的是同一个句柄，日志不会分叉到两处
    let other = tempfile::tempdir().expect("临时目录");
    let second =
        hm_app::logging::init_logging_once(Some(other.path().to_path_buf())).expect("同一句柄");
    assert!(Arc::ptr_eq(&first, &second));

    tracing::warn!(r"[boot] early line userData=C:\Users\alice\AppData");
    // panic hook 已装：被 catch_unwind 接住的 panic 也要落盘
    let caught = std::panic::catch_unwind(|| panic!("boom-early"));
    assert!(caught.is_err());

    let text = std::fs::read_to_string(logs.join(hm_app::logging::LOG_FILE_NAME)).expect("读日志");
    assert!(
        text.contains(r"early line userData=<HOME>\AppData"),
        "{text}"
    );
    assert!(text.contains("[panic]"), "{text}");
    assert!(text.contains("boom-early"), "{text}");
    assert!(!other.path().join(hm_app::logging::LOG_FILE_NAME).exists());
}
