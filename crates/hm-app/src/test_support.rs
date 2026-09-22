//! 测试夹具：不起真 webview 的 Tauri 应用（`tauri::test::MockRuntime`）。
//!
//! 用途只有一个——验证事件**投递面**：Rust 侧的 `WebviewWindow::listen` 注册的监听器目标是
//! `EventTarget::WebviewWindow { label }`，与前端 shim 的 `listen(.., { target })` 同一口径
//! （tauri 2.11.5 `webview/webview_window.rs` 的 `Listener` 实现），所以「某扇窗收到几份」
//! 在这里数出来的数与真窗口里 JS 监听器收到的一致。

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use tauri::test::MockRuntime;
use tauri::{Listener as _, Manager as _};

/// 建一个带若干窗口的 MockRuntime 应用。
pub fn mock_app(labels: &[&str]) -> tauri::App<MockRuntime> {
    let app = tauri::test::mock_builder()
        .build(tauri::test::mock_context(tauri::test::noop_assets()))
        .expect("mock app");
    for label in labels {
        tauri::WebviewWindowBuilder::new(&app, *label, tauri::WebviewUrl::default())
            .build()
            .expect("mock window");
    }
    app
}

/// 每个窗口一个计数器：挂在该窗口自己的 `listen` 上（目标 = 本窗口）。
pub type Counters = HashMap<String, Arc<AtomicUsize>>;

pub fn count_window_events(
    app: &tauri::AppHandle<MockRuntime>,
    labels: &[&str],
    channel: &str,
) -> Counters {
    let mut out = Counters::new();
    for label in labels {
        let win = app.get_webview_window(label).expect("窗口存在");
        let n = Arc::new(AtomicUsize::new(0));
        let hit = Arc::clone(&n);
        win.listen(channel, move |_| {
            hit.fetch_add(1, Ordering::SeqCst);
        });
        out.insert((*label).to_string(), n);
    }
    out
}

/// 读某窗口的计数。
pub fn count(c: &Counters, label: &str) -> usize {
    c.get(label).map_or(0, |n| n.load(Ordering::SeqCst))
}
