//! 宿主桥（台账 §4.3 推荐第 4 条）：仍经 `window.__TAURI__.core.invoke` / `event.listen`
//! （`tauri.conf.json` 的 `app.withGlobalTauri: true` 已注入），不依赖 `tauri-sys`。审阅工具 D2 与
//! cascade-smoke 的 `tauri-mock.js` 替的正是这个全局对象，所以两套替身可原样驱动 WASM 页面，
//! 做 TS 构建 ↔ WASM 构建的截图对拍。无宿主时读内置样例帧（同源静态文件）。
//!
//! 三层：
//! - **类型化命令** [`cmd`]：请求按 serde 序列化成 Tauri 的具名参数对象，回包按声明类型反序列化
//!   （契约类型在 `hm_contract::ipc`）。命令名 = 通道名 kebab → snake（`get-state` → `get_state`，同 TS
//!   `ipcCommandName`），两种写法都收。
//! - **状态流** [`subscribe_frames`]：`state` / `state-shard` / `i18n` 三条流的原始载荷（[`FrameMsg`]），
//!   合帧语义在 `state.rs`（`FrameMerger`，逐行复刻 TS `tauri/api.ts` 的 `createStateBridge`）。
//!   **w0-channel 合入后只改这一个函数**：三条流改成每窗 `tauri::ipc::Channel`（原始字节）时，把三个
//!   `listen_own` 换成一次订阅命令 + `new __TAURI__.core.Channel()` 的 `onmessage`，按消息种类仍产出
//!   同样的 [`FrameMsg`]（字节 → `serde_json::from_slice`），`state.rs` 与页面零改动。
//! - **单播事件** [`listen_event`] / [`listen_raw`]：`clipboard-deck` / `focus-main` / `overlay-notify` /
//!   `main-hidden-to-tray`，一律只收发给本窗口的（同 TS `listenOwn`，AR-04）。
//!
//! Promise → Future 用本文件的 [`promise_future`]（Promise 回调 + 单次信道，不引
//! wasm-bindgen-futures 直接依赖——依赖白名单只放行 hm-contract）；`async fn` 由
//! `leptos::task::spawn_local` 驱动。
//!
//! PoC 时代的回调式接口（[`invoke`] / [`listen`] / [`on_settle`] / [`fetch_text`]）保留给
//! `overlay.rs` / `status.rs` 的帧打点页面（批 2 / 4 再替换）。

use std::cell::RefCell;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use js_sys::{Array, Function, Object, Promise, Reflect};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

type Settle = Box<dyn FnOnce(Result<JsValue, JsValue>)>;

/* ───────────────────────── 全局面 ───────────────────────── */

/// `window.__TAURI__.<ns>`；不存在（普通浏览器 / 单测）时为 `None`。
fn tauri_namespace(ns: &str) -> Option<JsValue> {
    let win = web_sys::window()?;
    let tauri = Reflect::get(&win, &JsValue::from_str("__TAURI__")).ok()?;
    if !tauri.is_object() {
        return None;
    }
    let obj = Reflect::get(&tauri, &JsValue::from_str(ns)).ok()?;
    obj.is_object().then_some(obj)
}

/// 宿主桥是否可用（真 Tauri 或测试替身）。
pub fn has_tauri() -> bool {
    tauri_namespace("core").is_some() && tauri_namespace("event").is_some()
}

fn get_path(root: &JsValue, path: &[&str]) -> Option<JsValue> {
    let mut cur = root.clone();
    for key in path {
        if !cur.is_object() {
            return None;
        }
        cur = Reflect::get(&cur, &JsValue::from_str(key)).ok()?;
    }
    Some(cur)
}

/// 当前窗口 label（同 TS `currentWindowLabel`）：优先
/// `__TAURI__.webviewWindow.getCurrentWebviewWindow().label`，其次
/// `__TAURI_INTERNALS__.metadata.currentWebview.label`；都取不到（替身 / 普通浏览器）为 `None`。
pub fn current_window_label() -> Option<String> {
    let win: JsValue = web_sys::window()?.into();
    let from_api = get_path(&win, &["__TAURI__", "webviewWindow"]).and_then(|ww| {
        let getter: Function = Reflect::get(&ww, &JsValue::from_str("getCurrentWebviewWindow"))
            .ok()?
            .dyn_into()
            .ok()?;
        let current = Reflect::apply(&getter, &ww, &Array::new()).ok()?;
        Reflect::get(&current, &JsValue::from_str("label"))
            .ok()?
            .as_string()
    });
    from_api
        .or_else(|| {
            get_path(
                &win,
                &["__TAURI_INTERNALS__", "metadata", "currentWebview", "label"],
            )
            .and_then(|v| v.as_string())
        })
        .filter(|label| !label.is_empty())
}

fn call_method(ns: &str, method: &str, args: &Array) -> Result<JsValue, JsValue> {
    let obj = tauri_namespace(ns).ok_or_else(|| JsValue::from_str("window.__TAURI__ 不可用"))?;
    let func: Function = Reflect::get(&obj, &JsValue::from_str(method))?.dyn_into()?;
    Reflect::apply(&func, &obj, args)
}

/* ───────────────────────── 错误 ───────────────────────── */

/// 桥调用失败的原因。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BridgeError {
    /// 没有宿主桥（普通浏览器 / 单测，`window.__TAURI__` 不在）
    NoHost,
    /// 请求序列化失败（serde 报错原文）
    Encode(String),
    /// 宿主拒绝：invoke 的 Promise reject（命令返回 Err、未登记、ACL 拒绝……），附宿主给的文本
    Rejected(String),
    /// 回包形状与声明的类型对不上（serde 报错原文）
    Decode(String),
}

impl fmt::Display for BridgeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoHost => f.write_str("no host bridge (window.__TAURI__ missing)"),
            Self::Encode(e) => write!(f, "request encode failed: {e}"),
            Self::Rejected(e) => write!(f, "host rejected: {e}"),
            Self::Decode(e) => write!(f, "reply decode failed: {e}"),
        }
    }
}

impl std::error::Error for BridgeError {}

/// JS 异常 / reject 值 → 可读文本：字符串原样，Error 取 `message`，其余 JSON 化。
pub fn js_error_text(err: &JsValue) -> String {
    if let Some(s) = err.as_string() {
        return s;
    }
    if let Some(msg) = Reflect::get(err, &JsValue::from_str("message"))
        .ok()
        .and_then(|m| m.as_string())
    {
        return msg;
    }
    json_text(err).unwrap_or_else(|| format!("{err:?}"))
}

/* ───────────────────────── 命令 ───────────────────────── */

/// 通道名 → Tauri 命令名（kebab → snake；已是 snake 的原样）。同 TS `ipcCommandName`。
pub fn command_name(channel: &str) -> String {
    channel.replace('-', "_")
}

/// 请求 → Tauri 具名参数对象。`null`（`()` / `None`）= 不带参数，与 TS 桥「undefined 整键省略」同口径。
fn encode_args<Req: Serialize + ?Sized>(req: &Req) -> Result<Option<JsValue>, BridgeError> {
    let value = serde_json::to_value(req).map_err(|e| BridgeError::Encode(e.to_string()))?;
    if value.is_null() {
        return Ok(None);
    }
    let text = serde_json::to_string(&value).map_err(|e| BridgeError::Encode(e.to_string()))?;
    js_sys::JSON::parse(&text)
        .map(Some)
        .map_err(|e| BridgeError::Encode(js_error_text(&e)))
}

/// 回包 JS 值 → JSON 文本；`undefined`（命令返回 `()`）按 `null` 处理。
fn reply_text(value: &JsValue) -> String {
    if value.is_undefined() {
        return "null".to_owned();
    }
    json_text(value).unwrap_or_else(|| "null".to_owned())
}

fn invoke_with(cmd: &str, args: Option<&JsValue>) -> Result<Promise, BridgeError> {
    if tauri_namespace("core").is_none() {
        return Err(BridgeError::NoHost);
    }
    let list = Array::new();
    list.push(&JsValue::from_str(cmd));
    if let Some(args) = args {
        list.push(args);
    }
    call_method("core", "invoke", &list)
        .and_then(|p| p.dyn_into::<Promise>())
        .map_err(|e| BridgeError::Rejected(js_error_text(&e)))
}

/// 类型化命令（WASM-BRIEF-w1 §2 约定签名）。
///
/// - `name`：通道名（`"get-arena-runs"`）或命令名（`"get_arena_runs"`）；
/// - `req`：具名参数对象，形状与 TS `IPC_ARG_NAMES` 一致（如 `set-lang` 传 `{"lang": "en-US"}`）。
///   无参命令传 `&()`（序列化为 `null` → 不带参数）；
/// - `Resp`：回包类型（`hm_contract::ipc::*` / `hm_contract::types::*`）；命令返回 `()` 时写 `()`。
///
/// 失败信封 `{ ok: false, error }` 不在这里拆：要区分就把 `Resp` 写成
/// `hm_contract::ipc::IpcReply<T>`。
pub async fn cmd<Req, Resp>(name: &str, req: &Req) -> Result<Resp, BridgeError>
where
    Req: Serialize + ?Sized,
    Resp: DeserializeOwned,
{
    let args = encode_args(req)?;
    let promise = invoke_with(&command_name(name), args.as_ref())?;
    let value = promise_future(&promise)
        .await
        .map_err(|e| BridgeError::Rejected(js_error_text(&e)))?;
    serde_json::from_str(&reply_text(&value)).map_err(|e| BridgeError::Decode(e.to_string()))
}

/// 发出命令、不等回包（`renderer-ready` 一类）：失败只记日志。
pub fn fire(name: &'static str) {
    leptos::task::spawn_local(async move {
        if let Err(err) = cmd::<(), Value>(name, &()).await {
            leptos::logging::warn!("[hm-ui] {name} 失败：{err}");
        }
    });
}

/// `window.__TAURI__.core.invoke(cmd)`（PoC 回调式接口，只用于无参命令）。
pub fn invoke(cmd: &str) -> Result<Promise, JsValue> {
    let args = Array::new();
    args.push(&JsValue::from_str(cmd));
    call_method("core", "invoke", &args)?.dyn_into::<Promise>()
}

/* ───────────────────────── Promise → Future ───────────────────────── */

struct Slot<T> {
    value: Option<T>,
    closed: bool,
    waker: Option<Waker>,
}

/// 单次信道的发送端：`send` 一次；未发送就丢弃时，接收端得到 `None`。
pub struct Sender<T>(Rc<RefCell<Slot<T>>>);

/// 单次信道的接收端（`Future<Output = Option<T>>`）。
pub struct Receiver<T>(Rc<RefCell<Slot<T>>>);

/// 单线程单次信道（wasm 只有一个线程；Leptos 的 `spawn_local` 驱动接收端）。
pub fn oneshot<T>() -> (Sender<T>, Receiver<T>) {
    let slot = Rc::new(RefCell::new(Slot {
        value: None,
        closed: false,
        waker: None,
    }));
    (Sender(Rc::clone(&slot)), Receiver(slot))
}

impl<T> Sender<T> {
    /// 送出结果并唤醒接收端（先放下借用再唤醒，防唤醒路径里重入）。
    pub fn send(self, value: T) {
        let waker = {
            let mut slot = self.0.borrow_mut();
            slot.value = Some(value);
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let waker = {
            let mut slot = self.0.borrow_mut();
            slot.closed = true;
            slot.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl<T> Future for Receiver<T> {
    type Output = Option<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slot = self.0.borrow_mut();
        if let Some(value) = slot.value.take() {
            return Poll::Ready(Some(value));
        }
        if slot.closed {
            return Poll::Ready(None);
        }
        slot.waker = Some(cx.waker().clone());
        Poll::Pending
    }
}

/// Promise 落定 → Future（resolve → `Ok`，reject → `Err`）。
pub fn promise_future(promise: &Promise) -> impl Future<Output = Result<JsValue, JsValue>> {
    let (tx, rx) = oneshot();
    on_settle(promise, move |res| tx.send(res));
    async move {
        rx.await
            .unwrap_or_else(|| Err(JsValue::from_str("promise 回调被丢弃")))
    }
}

/// Promise 落定后回调一次（resolve → `Ok`，reject → `Err`）。
pub fn on_settle(promise: &Promise, done: impl FnOnce(Result<JsValue, JsValue>) + 'static) {
    let slot: Rc<RefCell<Option<Settle>>> = Rc::new(RefCell::new(Some(Box::new(done))));
    let on_ok = {
        let slot = Rc::clone(&slot);
        Closure::<dyn FnMut(JsValue)>::new(move |value: JsValue| {
            let done = slot.borrow_mut().take();
            if let Some(done) = done {
                done(Ok(value));
            }
        })
    };
    let on_err = Closure::<dyn FnMut(JsValue)>::new(move |err: JsValue| {
        let done = slot.borrow_mut().take();
        if let Some(done) = done {
            done(Err(err));
        }
    });
    let _chained = promise.then2(&on_ok, &on_err);
    // 两个回调只会有一个被调用；另一个随页面常驻（每次调用两个小闭包，数量随命令数线性、可接受）
    on_ok.forget();
    on_err.forget();
}

/* ───────────────────────── 事件 ───────────────────────── */

/// `event.listen` 的第三参：只收发给本窗口的（取不到 label 时退回 Any——宁可重复收，不要漏收）。
fn own_target_options() -> Option<JsValue> {
    let label = current_window_label()?;
    let target = Object::new();
    let options = Object::new();
    Reflect::set(
        &target,
        &JsValue::from_str("kind"),
        &JsValue::from_str("WebviewWindow"),
    )
    .ok()?;
    Reflect::set(
        &target,
        &JsValue::from_str("label"),
        &JsValue::from_str(&label),
    )
    .ok()?;
    Reflect::set(&options, &JsValue::from_str("target"), &target).ok()?;
    Some(options.into())
}

fn listen_with(
    event: &str,
    options: Option<JsValue>,
    mut on_payload: impl FnMut(JsValue) + 'static,
) -> Result<Promise, JsValue> {
    let handler = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        let payload =
            Reflect::get(&ev, &JsValue::from_str("payload")).unwrap_or(JsValue::UNDEFINED);
        on_payload(payload);
    });
    let args = Array::new();
    args.push(&JsValue::from_str(event));
    args.push(handler.as_ref());
    if let Some(options) = options {
        args.push(&options);
    }
    let promise = call_method("event", "listen", &args)?.dyn_into::<Promise>()?;
    // 订阅伴随页面整个生命周期（主窗 / 悬浮层都不退订），回调闭包交给 JS GC
    handler.forget();
    Ok(promise)
}

/// `window.__TAURI__.event.listen(event, handler)`（Any 目标，PoC 页面用），回调收到 `event.payload`。
pub fn listen(event: &str, on_payload: impl FnMut(JsValue) + 'static) -> Result<Promise, JsValue> {
    listen_with(event, None, on_payload)
}

/// 只收本窗口的事件（同 TS `listenOwn`），回调收到原始 `event.payload`。
pub fn listen_raw(
    event: &str,
    on_payload: impl FnMut(JsValue) + 'static,
) -> Result<Promise, BridgeError> {
    if !has_tauri() {
        return Err(BridgeError::NoHost);
    }
    listen_with(event, own_target_options(), on_payload)
        .map_err(|e| BridgeError::Rejected(js_error_text(&e)))
}

/// 只收本窗口的事件，载荷按 `T` 反序列化；形状不符的载荷丢弃并记一条日志。
pub fn listen_event<T: DeserializeOwned + 'static>(
    event: &'static str,
    mut on_value: impl FnMut(T) + 'static,
) -> Result<Promise, BridgeError> {
    listen_raw(event, move |payload| match decode_value::<T>(&payload) {
        Ok(value) => on_value(value),
        Err(err) => leptos::logging::warn!("[hm-ui] 事件 {event} 载荷不符：{err}"),
    })
}

/// JS 值 → `T`（经 JSON 文本）。
pub fn decode_value<T: DeserializeOwned>(value: &JsValue) -> Result<T, BridgeError> {
    serde_json::from_str(&reply_text(value)).map_err(|e| BridgeError::Decode(e.to_string()))
}

/* ───────────────────────── 状态流 ───────────────────────── */

/// 状态通道名（与 Rust `hm-app::state` 同值；TS `STATE_CHANNEL` 等）。
pub const STATE_CHANNEL: &str = "state";
/// 低频分片通道。
pub const STATE_SHARD_CHANNEL: &str = "state-shard";
/// 字典通道。
pub const I18N_CHANNEL: &str = "i18n";

/// 三条状态流的一条原始消息（载荷已解析成 JSON，未按契约反序列化——合帧在 `state.rs`）。
#[derive(Debug, Clone, PartialEq)]
pub enum FrameMsg {
    /// `state` 热帧（不带低频分片与字典）或整帧
    State(Value),
    /// `state-shard`：六片低频分片中变了的那几片
    Shard(Value),
    /// `i18n`：整份字典（键 → 文案）
    I18n(Value),
}

fn frame_listener(
    event: &'static str,
    wrap: fn(Value) -> FrameMsg,
    sink: Rc<RefCell<Box<dyn FnMut(FrameMsg)>>>,
) -> Result<Promise, BridgeError> {
    listen_raw(event, move |payload| {
        let Some(text) = json_text(&payload) else {
            return;
        };
        let value = match serde_json::from_str::<Value>(&text) {
            Ok(v) => v,
            Err(err) => {
                leptos::logging::warn!("[hm-ui] {event} 载荷解析失败：{err}");
                return;
            }
        };
        match sink.try_borrow_mut() {
            Ok(mut cb) => cb(wrap(value)),
            Err(_) => leptos::logging::warn!("[hm-ui] {event} 回调重入，丢弃一条"),
        }
    })
}

/// 订阅三条状态流（WASM-BRIEF-w1 §2 `subscribe_frames(cb)`）。三条订阅同时发起，全部挂上后返回
/// `Ok(())`——调用方随后发 `renderer-ready` 请宿主补发一帧（同 TS 桥的时序，防订阅窗口期漏帧）。
///
/// 现在走 `event.listen`（载荷是 JS 对象，先 `JSON.stringify` 再 `serde_json`）；w0-channel 合入后
/// 本函数改成每窗 Channel 订阅（见模块头），签名与 [`FrameMsg`] 不变。
pub async fn subscribe_frames(cb: impl FnMut(FrameMsg) + 'static) -> Result<(), BridgeError> {
    let sink: Rc<RefCell<Box<dyn FnMut(FrameMsg)>>> = Rc::new(RefCell::new(Box::new(cb)));
    // 与 TS createStateBridge 同序：i18n → state-shard → state
    let pending = [
        frame_listener(I18N_CHANNEL, FrameMsg::I18n, Rc::clone(&sink))?,
        frame_listener(STATE_SHARD_CHANNEL, FrameMsg::Shard, Rc::clone(&sink))?,
        frame_listener(STATE_CHANNEL, FrameMsg::State, sink)?,
    ];
    for promise in &pending {
        promise_future(promise)
            .await
            .map_err(|e| BridgeError::Rejected(js_error_text(&e)))?;
    }
    Ok(())
}

/* ───────────────────────── 浏览器杂项 ───────────────────────── */

/// JS 值 → JSON 文本；`undefined` / 函数 / 循环引用等 JSON 化不了的返回 `None`
/// （不走 `String::from(JsString)`：那条对 `undefined` 会 `unwrap_throw`）。
pub fn json_text(value: &JsValue) -> Option<String> {
    if value.is_undefined() {
        return None;
    }
    js_sys::JSON::stringify(value)
        .ok()
        .and_then(|s| JsValue::from(s).as_string())
}

/// 宿主载荷（JS 对象）→ JSON 文本（PoC 页面用；同 [`json_text`]）。
pub fn to_json_text(value: &JsValue) -> Option<String> {
    json_text(value)
}

/// 同源 GET 文本（样例帧 / 字典 / 图标 sprite）。
pub fn fetch_text(url: &str, done: impl FnOnce(Result<String, JsValue>) + 'static) {
    let Some(win) = web_sys::window() else {
        done(Err(JsValue::from_str("没有 window")));
        return;
    };
    let url_owned = url.to_owned();
    on_settle(&win.fetch_with_str(url), move |res| {
        let text = res.and_then(|resp| {
            let resp: web_sys::Response = resp.dyn_into()?;
            if !resp.ok() {
                return Err(JsValue::from_str(&format!(
                    "{url_owned}: HTTP {}",
                    resp.status()
                )));
            }
            resp.text()
        });
        match text {
            Ok(promise) => on_settle(&promise, move |r| {
                done(r.map(|v| v.as_string().unwrap_or_default()));
            }),
            Err(err) => done(Err(err)),
        }
    });
}

/// [`fetch_text`] 的 async 版。
pub async fn fetch_text_async(url: &str) -> Result<String, JsValue> {
    let (tx, rx) = oneshot();
    fetch_text(url, move |res| tx.send(res));
    rx.await
        .unwrap_or_else(|| Err(JsValue::from_str("fetch 回调被丢弃")))
}

fn local_storage() -> Option<JsValue> {
    let win: JsValue = web_sys::window()?.into();
    // 隐私模式 / 被禁用时访问器本身会抛：Reflect::get 的 Err 按「没有存储」处理
    let storage = Reflect::get(&win, &JsValue::from_str("localStorage")).ok()?;
    storage.is_object().then_some(storage)
}

fn storage_call(method: &str, args: &Array) -> Option<JsValue> {
    let storage = local_storage()?;
    let func: Function = Reflect::get(&storage, &JsValue::from_str(method))
        .ok()?
        .dyn_into()
        .ok()?;
    Reflect::apply(&func, &storage, args).ok()
}

/// `localStorage.getItem(key)`；存储不可用 / 缺键为 `None`。经 Reflect 调用，不需要 web-sys 的
/// `Storage` 特性（Cargo.toml 的特性表只随 §2 约定接口增补）。
pub fn storage_get(key: &str) -> Option<String> {
    let args = Array::new();
    args.push(&JsValue::from_str(key));
    storage_call("getItem", &args).and_then(|v| v.as_string())
}

/// `localStorage.setItem(key, value)`；返回是否写成（配额满 / 隐私模式为 false）。
pub fn storage_set(key: &str, value: &str) -> bool {
    let args = Array::new();
    args.push(&JsValue::from_str(key));
    args.push(&JsValue::from_str(value));
    storage_call("setItem", &args).is_some()
}

/// 调 DOM 对象上的方法（web-sys 没开对应特性的少数 API：`scrollIntoView({block})`、`matchMedia`）。
pub fn call_js_method(target: &JsValue, method: &str, args: &Array) -> Result<JsValue, JsValue> {
    let func: Function = Reflect::get(target, &JsValue::from_str(method))?.dyn_into()?;
    Reflect::apply(&func, target, args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_name_is_kebab_to_snake_and_idempotent() {
        assert_eq!(command_name("get-state"), "get_state");
        assert_eq!(
            command_name("deck-lib-save-current"),
            "deck_lib_save_current"
        );
        assert_eq!(command_name("get_state"), "get_state");
        assert_eq!(command_name("renderer-ready"), "renderer_ready");
    }

    #[test]
    fn bridge_error_display_names_the_cause() {
        assert!(BridgeError::NoHost.to_string().contains("no host"));
        assert!(BridgeError::Rejected("forbidden".into())
            .to_string()
            .contains("forbidden"));
        assert!(BridgeError::Decode("missing field".into())
            .to_string()
            .contains("missing field"));
    }

    #[test]
    fn oneshot_delivers_value_and_reports_drop() {
        use std::sync::Arc;
        use std::task::Wake;

        struct Noop;
        impl Wake for Noop {
            fn wake(self: Arc<Self>) {}
        }
        let waker = Waker::from(Arc::new(Noop));
        let mut cx = Context::from_waker(&waker);

        let (tx, mut rx) = oneshot::<u8>();
        assert_eq!(Pin::new(&mut rx).poll(&mut cx), Poll::Pending);
        tx.send(7);
        assert_eq!(Pin::new(&mut rx).poll(&mut cx), Poll::Ready(Some(7)));

        let (tx, mut rx) = oneshot::<u8>();
        drop(tx);
        assert_eq!(Pin::new(&mut rx).poll(&mut cx), Poll::Ready(None));
    }
}
