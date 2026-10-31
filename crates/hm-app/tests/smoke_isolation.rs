//! 冒烟隔离失败必须在日志、单实例和 WebView 初始化之前退出。
//! 子进程使用假的平台数据目录，回归时也不会触碰操作者的真实存档。

use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

#[test]
fn invalid_native_hold_exits_before_user_data_or_webview_initialization() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let root = tmp.path();
    let platform = root.join("platform-data");
    let smoke_parent = root.join("smoke-data");
    let result = root.join("smoke-result.txt");
    let stderr = root.join("stderr.txt");
    let mut command = Command::new(env!("CARGO_BIN_EXE_hearthmate"));
    command
        .args(["--smoke", "--smoke-hold-ms=300001"])
        .arg(format!("--smoke-result={}", result.display()))
        .env("HEARTHMATE_SMOKE_USER_DATA", &smoke_parent)
        .env("APPDATA", &platform)
        .env("XDG_CONFIG_HOME", &platform)
        .env("LOCALAPPDATA", root.join("local-data"))
        .env("WEBVIEW2_USER_DATA_FOLDER", root.join("webview-data"))
        .env_remove(hm_app::restart_guard::RESTART_WAIT_PID_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&stderr).expect("诊断输出"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().expect("运行实际入口");
    let start = Instant::now();
    let status = loop {
        if smoke_parent.exists() || platform.exists() || start.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            panic!("无效停留参数后仍初始化数据，或未及时退出");
        }
        if let Some(status) = child.try_wait().expect("查询进程") {
            break status;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let diagnostic = std::fs::read_to_string(stderr).unwrap();
    assert_eq!(status.code(), Some(1), "{diagnostic}");
    assert!(std::fs::read_to_string(result)
        .unwrap()
        .starts_with("SMOKE_FAIL smoke-hold:"));
    assert!(!platform.exists());
    assert!(!smoke_parent.exists());
    assert!(!root.join("webview-data").exists());
}

#[test]
fn failed_smoke_isolation_exits_without_touching_platform_user_data() {
    let tmp = tempfile::tempdir().expect("临时目录");
    let root = tmp.path();
    assert!(root.is_absolute(), "smoke-result 需要绝对路径");
    let blocked = root.join("not-a-directory");
    std::fs::write(&blocked, b"keep this file").expect("占用隔离父目录");
    let platform = root.join("platform-data");
    let result = root.join("smoke-result.txt");
    let stderr = root.join("stderr.txt");
    let mut command = Command::new(env!("CARGO_BIN_EXE_hearthmate"));
    command
        .arg("--smoke")
        .arg(format!("--smoke-result={}", result.display()))
        .env("HEARTHMATE_SMOKE_USER_DATA", &blocked)
        .env("APPDATA", &platform)
        .env("XDG_CONFIG_HOME", &platform)
        .env("LOCALAPPDATA", root.join("local-data"))
        .env("WEBVIEW2_USER_DATA_FOLDER", root.join("webview-data"))
        .env_remove(hm_app::restart_guard::RESTART_WAIT_PID_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(&stderr).expect("诊断输出"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().expect("运行实际应用入口");
    let started = Instant::now();
    let status = loop {
        // 旧实现会立刻在假的用户目录里建日志；及时结束这个测试进程，避免继续建窗。
        if platform.exists() || started.elapsed() > Duration::from_secs(15) {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "隔离失败后仍继续启动，或未及时退出：{}",
                std::fs::read_to_string(&stderr).unwrap_or_default()
            );
        }
        if let Some(status) = child.try_wait().expect("查询退出状态") {
            break status;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let diagnostic = std::fs::read_to_string(&stderr).expect("读取诊断");
    assert_eq!(status.code(), Some(1), "{diagnostic}");
    let body = std::fs::read_to_string(&result).expect("写明失败结果");
    assert!(
        body.starts_with("SMOKE_FAIL user-data-isolation:"),
        "{body}"
    );
    assert!(!platform.exists(), "不能退回平台用户目录");
    assert!(!root.join("webview-data").exists(), "不能启动 WebView");
    assert_eq!(std::fs::read(&blocked).unwrap(), b"keep this file");
}
