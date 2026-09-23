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

/* ─────────────── 闸门 HTTP 桩（WP-3A：出网期间不持锁的回归） ─────────────── */
//
// 用来复现「出网期间持锁」一类的旧行为：请求进来后先报到（`entered` 通道），再等测试
// 调 [`GatedHttp::open`] 才返回；期间测试线程去读别的状态、计时断言它不被挡住。

pub use gated::{within, GatedHttp};

mod gated {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{mpsc, Arc, Condvar, Mutex};

    use hm_data::net::http_client::{HttpClient, HttpError, HttpRequest};

    type Responder = Box<dyn Fn(&HttpRequest) -> Result<Vec<u8>, HttpError> + Send + Sync>;

    /// 闸门 HTTP 桩。
    pub struct GatedHttp {
        open: Mutex<bool>,
        cv: Condvar,
        entered: Mutex<mpsc::Sender<String>>,
        respond: Responder,
        /// 累计请求数
        pub calls: AtomicUsize,
        in_flight: AtomicUsize,
        /// 同时在途的最大请求数
        pub max_in_flight: AtomicUsize,
    }

    impl std::fmt::Debug for GatedHttp {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("GatedHttp")
                .field("calls", &self.calls.load(Ordering::SeqCst))
                .finish_non_exhaustive()
        }
    }

    impl GatedHttp {
        /// 新建（闸门关着）。返回桩与「请求已进来」的通知通道（每个请求报一次 URL）。
        pub fn new(
            respond: impl Fn(&HttpRequest) -> Result<Vec<u8>, HttpError> + Send + Sync + 'static,
        ) -> (Arc<Self>, mpsc::Receiver<String>) {
            let (tx, rx) = mpsc::channel();
            (
                Arc::new(Self {
                    open: Mutex::new(false),
                    cv: Condvar::new(),
                    entered: Mutex::new(tx),
                    respond: Box::new(respond),
                    calls: AtomicUsize::new(0),
                    in_flight: AtomicUsize::new(0),
                    max_in_flight: AtomicUsize::new(0),
                }),
                rx,
            )
        }

        /// 一律失败的桩。
        pub fn failing() -> (Arc<Self>, mpsc::Receiver<String>) {
            Self::new(|_| Err(HttpError::Network("stub".to_string())))
        }

        /// 放行全部（已在等的与之后的）请求。
        pub fn open(&self) {
            *self
                .open
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            self.cv.notify_all();
        }
    }

    impl HttpClient for GatedHttp {
        fn fetch_bytes_limited(&self, req: &HttpRequest) -> Result<Vec<u8>, HttpError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let now = self.in_flight.fetch_add(1, Ordering::SeqCst) + 1;
            self.max_in_flight.fetch_max(now, Ordering::SeqCst);
            if let Ok(tx) = self.entered.lock() {
                let _ = tx.send(req.url.clone());
            }
            let mut open = self
                .open
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while !*open {
                open = self
                    .cv
                    .wait(open)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            drop(open);
            let out = (self.respond)(req);
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            out
        }
    }

    /// 在另一条线程上跑 `f`，最多等 `within`：超时返回 `None`（被挡住了）。
    ///
    /// 被挡住的线程不会被杀掉，调用方随后要放行闸门让它自己跑完。
    pub fn within<T: Send + 'static>(
        within: std::time::Duration,
        f: impl FnOnce() -> T + Send + 'static,
    ) -> Option<(T, std::time::Duration)> {
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let started = std::time::Instant::now();
            let out = f();
            let _ = tx.send((out, started.elapsed()));
        });
        rx.recv_timeout(within).ok()
    }
}

/* ─────────────── TS 契约扫描（C1-01 运行期契约测试） ─────────────── */

/// `src/shared/types.ts` 里 `export interface <name>` 的**顶层**字段名（含 `extends` 父接口）。
///
/// 运行期契约测试（C1-01）拿它对生产实际发出的 JSON 键集：静态守卫
/// （`tests/ts_contract.rs`）只比 Rust 类型与 TS 接口的字段名，手拼 / 漏填的字段照不出。
pub fn ts_interface_fields(name: &str) -> std::collections::BTreeSet<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/shared/types.ts");
    let src = std::fs::read_to_string(&path).expect("读 src/shared/types.ts");
    let src = strip_ts_comments(&src);
    let head = format!("export interface {name} ");
    let start = src
        .find(&head)
        .unwrap_or_else(|| panic!("types.ts 里没有 interface {name}"));
    let rest = &src[start + head.len()..];
    let brace = rest.find('{').expect("接口体");
    let parents: Vec<String> = rest[..brace]
        .trim()
        .strip_prefix("extends ")
        .map(|e| e.split(',').map(|s| s.trim().to_string()).collect())
        .unwrap_or_default();
    let mut depth = 0usize;
    let mut body_end = brace;
    for (i, ch) in rest[brace..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    body_end = brace + i;
                    break;
                }
            }
            _ => {}
        }
    }
    let body = &rest[brace + 1..body_end];
    let mut out = std::collections::BTreeSet::new();
    let mut depth = 0usize;
    let mut line = String::new();
    let flush = |line: &mut String, out: &mut std::collections::BTreeSet<String>| {
        if let Some((key, _)) = line.trim().split_once(':') {
            let key = key
                .trim()
                .trim_start_matches("readonly ")
                .trim_end_matches('?')
                .trim();
            if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                out.insert(key.to_string());
            }
        }
        line.clear();
    };
    for ch in body.chars() {
        match ch {
            '{' | '[' | '(' | '<' => {
                depth += 1;
                line.push(ch);
            }
            '}' | ']' | ')' | '>' => {
                depth = depth.saturating_sub(1);
                line.push(ch);
            }
            ';' | '\n' if depth == 0 => flush(&mut line, &mut out),
            _ => line.push(ch),
        }
    }
    flush(&mut line, &mut out);
    for parent in parents {
        out.extend(ts_interface_fields(&parent));
    }
    out.retain(|f| !f.starts_with("__"));
    out
}

fn strip_ts_comments(src: &str) -> String {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '/' && chars.get(i + 1) == Some(&'/') {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
        } else if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/* ─────────────── 引擎夹具（WP-2B：引擎宿主 / 接线测试） ─────────────── */

/// 一台空卡库的真引擎（规则表取仓库根的 `data/rules`，与 `engine::tests` 同一口径）。
pub fn test_engine() -> crate::engine::Engine {
    let dir = std::env::temp_dir().join("hm-engine-host-test-cards");
    let db = hm_data::cards::CardsDb::new(dir, hm_data::cards::db::CardsDbOptions::default());
    let rules = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data/rules");
    crate::engine::Engine::new(Arc::new(db), "zhCN", &rules)
}

/// 真实竞技场对局日志的开头 `n` 行（`CREATE_GAME` 起，喂 400 行以上必然建出一局）。
pub fn real_arena_log_head(n: usize) -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/golden/power/real-arena-underground-2026-09-10/input.log");
    std::fs::read_to_string(&path)
        .expect("读真实日志夹具")
        .lines()
        .take(n)
        .map(str::to_string)
        .collect()
}

/// 带一份测试上下文（临时目录里的设置与存储）的 MockRuntime 应用（C1-09 接线测试）。
///
/// 上下文由应用托管（与生产的 `app.manage(AppContext)` 同形），编排函数经 `AppHandle<MockRuntime>`
/// 取它。返回的临时目录要活到测试结束。
pub fn mock_app_with_ctx(labels: &[&str]) -> (tauri::App<MockRuntime>, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("临时目录");
    let app = mock_app(labels);
    app.manage(crate::context::test_context(dir.path()));
    (app, dir)
}
