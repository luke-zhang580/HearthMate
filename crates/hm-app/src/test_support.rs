//! 单测共用的并发桩（WP-3A）：阻塞在闸门上的 HTTP 客户端。
//!
//! 用来复现「出网期间持锁」一类的旧行为：请求进来后先报到（`entered` 通道），再等测试
//! 调 [`GatedHttp::open`] 才返回；期间测试线程去读别的状态、计时断言它不被挡住。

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
