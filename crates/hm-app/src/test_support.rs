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

/* ─────────────── 状态流 Channel 抓包（w0-channel） ─────────────── */

/// 一条 Channel 收到的原始字节消息，按到达顺序。
pub type CapturedFrames = Arc<std::sync::Mutex<Vec<Vec<u8>>>>;

/// 一条把收到的原始字节记下来的状态流 Channel（`Channel::new` 的回调直接抓包，不起 webview）。
pub fn capture_channel() -> (crate::state::FrameChannel, CapturedFrames) {
    let got: CapturedFrames = Arc::new(std::sync::Mutex::new(Vec::new()));
    let sink = Arc::clone(&got);
    let channel = crate::state::FrameChannel::new(move |body| {
        match body {
            tauri::ipc::InvokeResponseBody::Raw(bytes) => sink.lock().expect("抓包").push(bytes),
            tauri::ipc::InvokeResponseBody::Json(text) => {
                panic!("状态流只写原始字节，收到 JSON：{text}")
            }
        }
        Ok(())
    });
    (channel, got)
}

/// 一条每次都写失败的 Channel（窗口已死 / 事件循环已关），记下被写了几次。
pub fn failing_channel() -> (crate::state::FrameChannel, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let hits = Arc::clone(&calls);
    let channel = crate::state::FrameChannel::new(move |_| {
        hits.fetch_add(1, Ordering::SeqCst);
        Err(tauri::Error::WindowNotFound)
    });
    (channel, calls)
}

/// 抓到的消息按帧格式拆成（流, 载荷 JSON）。
pub fn decode_frames(got: &CapturedFrames) -> Vec<(hm_core::ipc::StreamKind, serde_json::Value)> {
    got.lock()
        .expect("抓包")
        .iter()
        .map(|bytes| {
            let (kind, body) = hm_core::ipc::decode_stream_message(bytes).expect("标签可识别");
            (kind, serde_json::from_slice(body).expect("载荷是 JSON"))
        })
        .collect()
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

/* ─────────────── 契约字段表（C1-01 运行期契约测试的 Rust 真源，r15-contract-rs） ─────────────── */

/// 契约类型 `T` 的**顶层**线上字段名（serde 名，即 `rename_all = "camelCase"` 之后的那一份）。
///
/// 运行期契约测试（C1-01）拿它对生产实际发出的 JSON 键集：手拼 / 漏填 / `#[serde(skip)]` 错放这类
/// 「类型对、实际发出的键不对」的问题只有对着真实帧才照得出。字段表直接从 Rust 类型反射，不读任何 TS
/// （r15 起；此前读 ts-rs 生成物 `src/shared/contract/*.ts`，删 TS 后那条路会零匹配或整片变红）。
///
/// 取法与 hm-core `tests/contract_roundtrip.rs` 的 `serde_field_names` 同一机关：serde 派生的结构体
/// 反序列化把全部字段名（`const FIELDS`）交给 `Deserializer::deserialize_struct`，[`FieldProbe`] 只认
/// 这一个入口，记下字段名就报错收手——不构造值，所以不要样本、也不要求 `T: Default`。
///
/// 与 ts-rs 生成物同一口径的前提（hm-contract `types.rs` 头注释的约定，现状零例外）：
/// - `#[serde(skip)]` 的字段两边都没有；带 `skip_serializing_if` 的字段两边都有（TS 里是 `f?: T`）；
/// - 不用 `flatten`、手写 `Deserialize`：那样不走 `deserialize_struct`，这里直接 panic，不会静默给空表；
/// - 不用 `alias` / 单向 `skip_serializing` / `skip_deserializing`：那样本表与实际发出的键对不上，
///   调用方的严格相等断言随即变红（不会假绿）。
///
/// 并存期（TS 未删）由本文件 `tests::rust_field_tables_match_ts_contract` 逐类型对拍两份口径。
pub fn contract_fields<T: serde::de::DeserializeOwned>() -> std::collections::BTreeSet<String> {
    let mut seen = None;
    let probe = T::deserialize(FieldProbe(&mut seen));
    let name = std::any::type_name::<T>();
    let fields = match (probe, seen) {
        (Err(_), Some(fields)) => fields,
        (Err(e), None) => panic!(
            "{name} 不走 deserialize_struct（flatten / 手写 Deserialize / 非结构体），取不到字段表：{e}"
        ),
        (Ok(_), _) => panic!("{name}：字段探针不该产出值"),
    };
    fields.iter().map(|f| (*f).to_string()).collect()
}

/// [`contract_fields`] 的探针：只认 `deserialize_struct`，记下字段名表就报错收工。
struct FieldProbe<'a>(&'a mut Option<&'static [&'static str]>);

impl<'de> serde::Deserializer<'de> for FieldProbe<'_> {
    type Error = serde::de::value::Error;

    fn deserialize_any<V: serde::de::Visitor<'de>>(self, _: V) -> Result<V::Value, Self::Error> {
        Err(serde::de::Error::custom("只认结构体"))
    }

    fn deserialize_struct<V: serde::de::Visitor<'de>>(
        self,
        _: &'static str,
        fields: &'static [&'static str],
        _: V,
    ) -> Result<V::Value, Self::Error> {
        *self.0 = Some(fields);
        Err(serde::de::Error::custom("字段名已记下"))
    }

    serde::forward_to_deserialize_any! {
        bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
        bytes byte_buf option unit unit_struct newtype_struct seq tuple
        tuple_struct map enum identifier ignored_any
    }
}

/* ─────────────── TS 契约扫描（并存期对拍专用；S2 删 src/shared 时连同下面的对拍用例一并删） ─────────────── */

/// 生成物 `src/shared/contract/*.ts` 里 `export type <name> = { … }` 的**顶层**字段名（D-1）。
///
/// r15 起运行期契约测试改读 Rust 真源 [`contract_fields`]；这里只剩并存期对拍
/// （`tests::rust_field_tables_match_ts_contract`）一个调用方，证明两份口径逐类型相同。
/// ts-rs 的对象形状是 `{ a: T, b?: U, }`：顶层按逗号切分。
pub fn ts_contract_fields(name: &str) -> std::collections::BTreeSet<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../src/shared/contract");
    let head = format!("export type {name} = {{");
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .expect("读 src/shared/contract")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "ts"))
        .collect();
    files.sort();
    for path in files {
        let src = strip_ts_comments(&std::fs::read_to_string(&path).expect("读生成物"));
        let Some(start) = src.find(&head) else {
            continue;
        };
        let body = &src[start + head.len()..];
        let mut out = std::collections::BTreeSet::new();
        let mut depth = 1usize;
        let mut seg = String::new();
        let flush = |seg: &mut String, out: &mut std::collections::BTreeSet<String>| {
            if let Some((key, _)) = seg.trim().split_once(':') {
                let key = key
                    .trim()
                    .trim_start_matches("readonly ")
                    .trim_end_matches('?')
                    .trim();
                if !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                    out.insert(key.to_string());
                }
            }
            seg.clear();
        };
        for ch in body.chars() {
            match ch {
                '{' | '[' | '(' | '<' => {
                    depth += 1;
                    seg.push(ch);
                }
                '}' | ']' | ')' | '>' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    seg.push(ch);
                }
                ',' if depth == 1 => flush(&mut seg, &mut out),
                _ => seg.push(ch),
            }
        }
        flush(&mut seg, &mut out);
        out.retain(|f| !f.starts_with("__"));
        return out;
    }
    panic!("src/shared/contract 里没有 export type {name}");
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
    // 总线的建帧函数（生产在 `app::boot` 注册；进程级，重复注册是空操作）。flush 后续钩子按应用托管，
    // 这里不挂：要测它的用例自己挂记录用的（见 `bus::tests`）
    crate::bus::register_serial_frame(crate::app::serial_frame);
    app.manage(crate::context::test_context(dir.path()));
    (app, dir)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{contract_fields, ts_contract_fields};

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|n| (*n).to_string()).collect()
    }

    /// [`contract_fields`] 的口径自测（不依赖任何 TS）：按 `rename_all` / `rename` 改名、
    /// `skip_serializing_if` 的字段在表里、`#[serde(skip)]` 的不在。
    #[test]
    fn contract_fields_reflects_serde_names() {
        // 字段名带前导 `_` 只为不触发「字段从未读取」；serde 的 camelCase 规则会把前导 `_` 吞掉
        #[derive(serde::Serialize, serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Probe {
            _plain_value: i64,
            #[serde(skip_serializing_if = "Option::is_none")]
            _maybe_value: Option<String>,
            #[serde(rename = "explicitName")]
            _renamed: Vec<Option<i64>>,
            #[serde(skip)]
            _internal: bool,
        }
        assert_eq!(
            contract_fields::<Probe>(),
            set(&["plainValue", "maybeValue", "explicitName"])
        );
        // 真契约类型：字段名是 serde 改名后的 camelCase
        let hs = contract_fields::<hm_core::types::HsVM>();
        assert!(hs.contains("processRunning") && hs.contains("hotkeyRegisterFailures"));
        assert!(
            !hs.iter().any(|f| f.contains('_')),
            "应是 camelCase：{hs:?}"
        );
    }

    /// 用了 `flatten` 的类型不走 `deserialize_struct`：取不到字段表时必须响亮地失败，不能给空表假绿。
    #[test]
    #[should_panic(expected = "取不到字段表")]
    fn contract_fields_refuses_flattened_types() {
        #[derive(serde::Deserialize)]
        struct Flat {
            _a: i64,
            #[serde(flatten)]
            _rest: std::collections::HashMap<String, serde_json::Value>,
        }
        let _ = contract_fields::<Flat>();
    }

    /// 并存期对拍：C1-01 运行期契约测试改读的 Rust 真源字段表，与此前读的 ts-rs 生成物
    /// （`src/shared/contract/*.ts`）逐类型相同——换真源不换口径。前 8 个是运行期契约测试实际用到的
    /// 类型，后 3 个是字段最多的几张表，压一压反射口径。
    ///
    /// S2（r15-del-ovl-ts）删 `src/shared/contract` 时，连同 [`ts_contract_fields`] 一起删掉本用例。
    #[test]
    fn rust_field_tables_match_ts_contract() {
        macro_rules! same {
            ($($ty:ident),+ $(,)?) => {$(
                let rust = contract_fields::<hm_core::types::$ty>();
                let ts = ts_contract_fields(stringify!($ty));
                assert!(!rust.is_empty(), concat!(stringify!($ty), "：Rust 字段表为空"));
                assert_eq!(
                    rust,
                    ts,
                    concat!(stringify!($ty), "：Rust 真源字段表与 ts-rs 生成物不一致")
                );
            )+};
        }
        same!(
            HsVM,
            CardsDbVM,
            CloudVM,
            CloudConstructedVM,
            CloudArenaClassesVM,
            CloudArenaClassRow,
            CloudArchetypeStat,
            MetaStatSourceEntry,
            AppState,
            AppSettings,
            CountersVM,
        );
    }
}
