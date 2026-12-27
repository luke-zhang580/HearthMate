//! 宿主桥通过 `window.__TAURI__.core.invoke` 与 `event.listen` 调用宿主。
//! 该全局对象由 Tauri 的 app.withGlobalTauri 配置注入，不依赖 tauri-sys；浏览器测试使用
//! tauri-mock.js 提供同名接口，驱动实际 WASM 页面。
//! 无宿主时测量包读取同源静态样例帧，入口见 state.rs。
//!
//! 三层：
//! - **类型化命令** [`cmd`]：请求按 serde 序列化成 Tauri 的具名参数对象，回包按声明类型反序列化
//!   （契约类型在 hm_contract::ipc）。命令名把通道名的连字符换成下划线，如 get-state → get_state；
//!   已使用下划线的命令名原样保留。
//! - **状态流** [`subscribe_frames`]：`state` / `state-shard` / `i18n` 三条流的原始载荷（[`FrameMsg`]），
//!   合帧语义在 `state.rs`（`FrameMerger`，按版本号合并快照与低频分片）。
//!   优先使用每窗 tauri::ipc::Channel（subscribe-state-stream，1 字节标签后接 JSON 字节），
//!   线上格式见 hm_contract::ipc::{decode_stream_message, StateStreamSubscribed, STATE_STREAM_FORMAT}；
//!   没有 `core.Channel` 或订阅失败时回落三个事件；两条路产出同样的 [`FrameMsg`]，`state.rs` 与页面不区分。
//!   Channel 路径按接收条数回执，节流由 stream_ack.rs 管理；事件回落不发送回执。
//! - **单播事件** [`listen_event`] / [`listen_raw`]：`clipboard-deck` / `focus-main` / `overlay-notify` /
//!   main-hidden-to-tray，使用本窗口 label 限定目标；取不到 label 时退回默认目标。
//!
//! Promise → Future 用本文件的 [`promise_future`]（Promise 回调 + 单次信道，不引
//! wasm-bindgen-futures 直接依赖——依赖白名单只放行 hm-contract）；`async fn` 由
//! `leptos::task::spawn_local` 驱动。
//!
//! 回调式 invoke、on_settle 与 fetch_text 用于帧测量入口和
//! 启动图标加载使用。

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use hm_contract::ipc::{
    commands, decode_stream_message, events, ArchetypeRefreshReply, IpcReply,
    StateStreamSubscribed, StreamKind, STATE_STREAM_FORMAT,
};
use js_sys::{Array, Function, Object, Promise, Reflect};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::stream_ack::{self, AckPacer, StreamAck, ACK_HEARTBEAT_MS};
use crate::timers::Timer;
use crate::value_de::ObjDe;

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

/// 当前窗口 label 优先取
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

/// 通道名中的连字符转为下划线；已是下划线形式时不变。
pub fn command_name(channel: &str) -> String {
    channel.replace('-', "_")
}

/// JSON 树直接转为 JS 值，避免悬浮层因 `encode_args` 链入 `serde_json::ser` 与 `zmij` 浮点表。
#[inline(never)]
fn value_to_js(v: &Value) -> JsValue {
    match v {
        Value::Null => JsValue::NULL,
        Value::Bool(b) => JsValue::from_bool(*b),
        Value::Number(n) => JsValue::from_f64(n.as_f64().unwrap_or(0.0)),
        Value::String(s) => JsValue::from_str(s),
        Value::Array(items) => {
            let arr = Array::new_with_length(u32::try_from(items.len()).unwrap_or(u32::MAX));
            for (i, elem) in items.iter().enumerate() {
                if let Ok(idx) = u32::try_from(i) {
                    arr.set(idx, value_to_js(elem));
                }
            }
            arr.into()
        }
        Value::Object(map) => {
            let obj = Object::new();
            for (k, val) in map {
                let _ = Reflect::set(&obj, &JsValue::from_str(k), &value_to_js(val));
            }
            obj.into()
        }
    }
}

/// 已序列化 JSON 请求转为 Tauri 具名参数；null（() / None）表示不传参数对象。
fn encode_args(value: &Value) -> Result<Option<JsValue>, BridgeError> {
    if value.is_null() {
        return Ok(None);
    }
    Ok(Some(value_to_js(value)))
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

/// 类型化命令。
///
/// - `name`：通道名（`"get-arena-runs"`）或命令名（`"get_arena_runs"`）；
/// - req：契约声明的具名参数对象，例如 set-lang 传 {"lang": "en-US"}。
///   无参命令传 `&()`（序列化为 `null` → 不带参数）；
/// - `Resp`：回包类型（`hm_contract::ipc::*` / `hm_contract::types::*`）；命令返回 `()` 时写 `()`。
///
/// 失败信封 `{ ok: false, error }` 不在这里拆：要区分就用 [`cmd_reply`]（回包 `hm_contract::ipc::IpcReply<T>`，
/// 不经它的 `Deserialize` 深拷贝回包树）；把 `Resp` 直接写成 `IpcReply<T>` 也行，只是大回包多一份拷贝。
///
/// 只是 [`call`] + [`decode_reply`] 的薄壳：发命令、等回包的异步状态机全窗口只有 [`call`] 一份，
/// 每个 `<Req, Resp>` 只单态化请求序列化与回包解码两小段。
pub async fn cmd<Req, Resp>(name: &str, req: &Req) -> Result<Resp, BridgeError>
where
    Req: Serialize + ?Sized,
    Resp: DeserializeOwned,
{
    let args = serde_json::to_value(req).map_err(|e| BridgeError::Encode(e.to_string()))?;
    let reply = call(name, args).await?;
    decode_reply(name, &reply)
}

/// 类型化命令，回包是非信封的契约类型、按 `data` 解（大回包用 `tree_de` 的字段读取器）：请求序列化、失败口径与上报同
/// [`cmd`]。解码函数经函数指针存进异步状态机、不再内联，每个调用点还多一份状态机：只给多处共用的写入口用（体积），
/// 单处调用照旧在自己的 async 块里 [`call`] 再 [`decode_reply_with`]。
pub(crate) async fn cmd_with<Req: Serialize + ?Sized, T>(
    name: &str,
    req: &Req,
    data: fn(&Value) -> Result<T, serde_json::Error>,
) -> Result<T, BridgeError> {
    let args = serde_json::to_value(req).map_err(|e| BridgeError::Encode(e.to_string()))?;
    let reply = call(name, args).await?;
    decode_reply_with(name, &reply, data)
}

/// 非泛型命令调用：`args` 是已序列化的具名参数对象（`Value::Null` = 不带参数），回包只解析成 JSON 树、不按契约解码
/// （再交给 [`decode_reply`]）。失败的口径与 [`cmd`] 相同：`Encode` / `NoHost` / `Rejected`，回包连 JSON 都解析不出时
/// `Decode` 并按命令名上报（[`report_decode`]）。
pub async fn call(name: &str, args: Value) -> Result<Value, BridgeError> {
    let args = encode_args(&args)?;
    let promise = invoke_with(&command_name(name), args.as_ref())?;
    let value = promise_future(&promise)
        .await
        .map_err(|e| BridgeError::Rejected(js_error_text(&e)))?;
    serde_json::from_str::<Value>(&reply_text(&value))
        .map_err(|e| decode_failed(name, e.to_string()))
}

/// [`call`] 的回包树 → 契约类型（[`ObjDe`] 后端，同 [`decode_text`]）；形状不符时按命令名上报，口径同 [`cmd`]。
/// 回包是 `IpcReply<T>` 时用 [`decode_ipc_reply`]。
pub fn decode_reply<T: DeserializeOwned>(name: &str, reply: &Value) -> Result<T, BridgeError> {
    decode_reply_with(name, reply, |v| T::deserialize(ObjDe(v)))
}

/// 大型回包复用 Fields 解码；错误上报与普通命令共用。
pub(crate) fn decode_reply_with<T>(
    name: &str,
    reply: &Value,
    data: fn(&Value) -> Result<T, serde_json::Error>,
) -> Result<T, BridgeError> {
    data(reply).map_err(|e| decode_failed(name, e.to_string()))
}

/// 类型化命令，回包是「数据或失败信封」：同 `cmd::<Req, IpcReply<T>>`，解码走 [`decode_ipc_reply`]（大回包少一份整树
/// 深拷贝）。
pub async fn cmd_reply<Req, T>(name: &str, req: &Req) -> Result<IpcReply<T>, BridgeError>
where
    Req: Serialize + ?Sized,
    T: DeserializeOwned,
{
    let args = serde_json::to_value(req).map_err(|e| BridgeError::Encode(e.to_string()))?;
    let reply = call(name, args).await?;
    decode_ipc_reply(name, &reply)
}

/// 大型数据使用树上解码，仍按同一顺序识别数据与失败信封。
pub(crate) async fn cmd_reply_with<Req: Serialize + ?Sized, T>(
    name: &str,
    req: &Req,
    data: fn(&Value) -> Result<T, serde_json::Error>,
) -> Result<IpcReply<T>, BridgeError> {
    let args = serde_json::to_value(req).map_err(|e| BridgeError::Encode(e.to_string()))?;
    let reply = call(name, args).await?;
    decode_ipc_reply_with(name, &reply, data)
}

/// `IpcReply` 两个变体都不匹配时的报错（`hm_contract::ipc::IpcReply` 手写 `Deserialize` 的原文案，逐字相同）。
const IPC_REPLY_MISMATCH: &str = "data did not match any variant of untagged enum IpcReply";

/// [`call`] 的回包树 → `IpcReply<T>`：与 `hm_contract::ipc::IpcReply` 手写的 `Deserialize` 同序同义——先试数据形状 `T`，
/// 再试失败信封 `IpcResult`，都不是时报 untagged 原文案（成败与报错文本逐例对拍，见单测）。区别只在路径：那份 impl
/// 要对任意反序列化器通用，第一步先把输入整棵读成一份新的 `Value` 才能逐变体试；输入本来就是 [`call`] 给的树时，
/// 这一步等于把整个回包深拷贝一遍（战绩分页 / 摘要 / 原型矩阵 / 卡组库这类大回包的内存峰值多一份）。
/// 这里直接在同一棵树上试两次，不拷贝。
pub fn decode_ipc_reply<T: DeserializeOwned>(
    name: &str,
    reply: &Value,
) -> Result<IpcReply<T>, BridgeError> {
    ipc_reply_from_tree(reply).map_err(|detail| decode_failed(name, detail.to_owned()))
}

/// 自定义数据读取器与普通回包共用失败信封及解码错误上报。
pub(crate) fn decode_ipc_reply_with<T>(
    name: &str,
    reply: &Value,
    data: fn(&Value) -> Result<T, serde_json::Error>,
) -> Result<IpcReply<T>, BridgeError> {
    ipc_reply_from_tree_with(reply, data).map_err(|detail| decode_failed(name, detail.to_owned()))
}

/// [`decode_ipc_reply`] 的纯函数部分（不上报，原生可测；`size_main_tests` 也对拍它）。
pub(crate) fn ipc_reply_from_tree<T: DeserializeOwned>(
    reply: &Value,
) -> Result<IpcReply<T>, &'static str> {
    ipc_reply_from_tree_with(reply, |v| T::deserialize(ObjDe(v)))
}

/// [`ipc_reply_from_tree`]，数据形状用 `data` 解（[`cmd_reply_with`]）：同序同义，先试数据、再试失败信封。
pub(crate) fn ipc_reply_from_tree_with<T>(
    reply: &Value,
    data: impl FnOnce(&Value) -> Result<T, serde_json::Error>,
) -> Result<IpcReply<T>, &'static str> {
    if let Ok(data) = data(reply) {
        return Ok(IpcReply::Data(data));
    }
    crate::tree_de::ipc_result(reply)
        .map(IpcReply::Failed)
        .map_err(|_| IPC_REPLY_MISMATCH)
}

/// `ArchetypeRefreshReply` 四个变体都不匹配时的报错（它 derive 的 `#[serde(untagged)]` 的原文案，逐字相同）。
const ARCHETYPE_REFRESH_MISMATCH: &str =
    "data did not match any variant of untagged enum ArchetypeRefreshReply";

/// `refresh-archetypes` 的回包树 → `ArchetypeRefreshReply`：与它 derive 的 `#[serde(untagged)]` 同序同义
/// ——依次试报告、已写入、已撤销、失败信封，都不是时报 untagged 原文案（成败、变体、报错文本逐例对拍，见
/// `size_main_tests`）。区别只在路径：derive 版先把回包缓冲成 serde 的 `Content`，再用 `ContentRefDeserializer` 逐变体
/// 试，给报告整棵（`DraftSlice` / `ArchetypeDiffReport` / `DraftAddition` / `DraftSkipped` …）编一份 `Content` 后端
/// 这里回包已是 call 给出的树，前三种变体直接使用 tree_de 字段读取器，失败信封使用 ObjDe，
/// 在同一棵树上试，不缓冲。唯一口径差同 [`ObjDe`]：结构体只收对象（宿主序列化结构体恒为对象）。
pub(crate) fn archetype_refresh_from_tree(
    reply: &Value,
) -> Result<ArchetypeRefreshReply, &'static str> {
    if let Ok(report) = crate::tree_de::archetype_report(reply) {
        return Ok(ArchetypeRefreshReply::Report(report));
    }
    if let Ok(applied) = crate::tree_de::archetype_applied(reply) {
        return Ok(ArchetypeRefreshReply::Applied(applied));
    }
    if let Ok(reverted) = crate::tree_de::archetype_reverted(reply) {
        return Ok(ArchetypeRefreshReply::Reverted(reverted));
    }
    crate::tree_de::ipc_result(reply)
        .map(ArchetypeRefreshReply::Failed)
        .map_err(|_| ARCHETYPE_REFRESH_MISMATCH)
}

/// [`archetype_refresh_from_tree`] + 形状不符时按命令名上报（口径同 [`decode_reply`]）。
pub fn decode_archetype_refresh(
    name: &str,
    reply: &Value,
) -> Result<ArchetypeRefreshReply, BridgeError> {
    archetype_refresh_from_tree(reply).map_err(|detail| decode_failed(name, detail.to_owned()))
}

/// 回包解码失败：上报（[`report_decode`]）并给出 `Decode` 错误。
fn decode_failed(name: &str, detail: String) -> BridgeError {
    let err = BridgeError::Decode(detail);
    report_decode(name, &err);
    err
}

thread_local! {
    /// 已上报回包解码失败的命令集合；同一规范命令名在页面生命周期内只上报一次。
    static DECODE_REPORTED: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
}

/// 这次回包解码失败要不要落宿主日志：同一命令只落第一次（同一份契约漂移不会每次刷屏）；日志通道自己不报
/// （防循环）。两种命令名写法算同一个命令。
fn first_decode_failure(seen: &mut HashSet<String>, name: &str) -> bool {
    let cmd = command_name(name);
    cmd != "renderer_log" && seen.insert(cmd)
}

/// 回包与声明类型不匹配时，每次写控制台，宿主日志按规范命令名
/// 仅记录首次失败；日志通道自己不再上报。
fn report_decode(name: &str, err: &BridgeError) {
    let message = format!("[hm-ui] {name} 回包解码失败：{err}");
    leptos::logging::error!("{message}");
    if DECODE_REPORTED.with_borrow_mut(|seen| first_decode_failure(seen, name)) {
        send_renderer_log(message);
    }
}

/// 经 `renderer-log` 落宿主日志；无宿主时什么也不做，日志通道本身失败不再上报（避免循环）。
fn send_renderer_log(message: String) {
    if !has_tauri() {
        return;
    }
    leptos::task::spawn_local(async move {
        let args = serde_json::json!({ "payload": { "level": "error", "message": message } });
        // 日志通道失败时不再上报，以免循环。
        let _ = call("renderer_log", args).await;
    });
}

/// JSON 文本 → `T`：先解成 `serde_json::Value`，再在树上解（[`ObjDe`]）。
///
/// 契约回包与整帧复用 Value 树上的 ObjDe 解码，避免为每个类型再单态化文本反序列化后端。
/// 合法输入与 from_str::<T> 结果相同；此路径错误文本不带原 JSON 的行列号。
fn decode_text<T: DeserializeOwned>(text: &str) -> Result<T, BridgeError> {
    let tree =
        serde_json::from_str::<Value>(text).map_err(|e| BridgeError::Decode(e.to_string()))?;
    T::deserialize(ObjDe(&tree)).map_err(|e| BridgeError::Decode(e.to_string()))
}

/// 发出命令、不等回包（`renderer-ready` 一类）：失败只记日志。
pub fn fire(name: &'static str) {
    leptos::task::spawn_local(async move {
        if let Err(err) = call(name, Value::Null).await {
            dev_warn!("[hm-ui] {name} 失败：{err}");
        }
    });
}

/// 页面拉取失败但界面只画失败态时用：控制台打一条，再经 `renderer-log` 落宿主日志，
/// 将页面失败保留到诊断日志中。
/// 无宿主时只写控制台；Decode 已由命令解码层上报，这里不重复发送。
pub fn report_error(what: &str, err: &BridgeError) {
    let message = format!("[hm-ui] {what} 失败：{err}");
    leptos::logging::error!("{message}");
    if matches!(err, BridgeError::NoHost | BridgeError::Decode(_)) {
        return;
    }
    send_renderer_log(message);
}

/// 发出命令、不等回包、落定也不回 wasm（致命兜底 `fatal.rs` 用）：invoke 当场同步发出，Promise 的拒绝交给
/// JS 内建 `Boolean` 吞掉——日志通道自己失败时不能再制造一条 unhandledrejection（否则上报 → 拒绝 … 循环），
/// 也不能挂 wasm 回调（`panic = "abort"`：panic hook 返回即 trap）。无宿主或发不出去时返回 `false`。
pub fn invoke_detached(name: &str, args: &JsValue) -> bool {
    let Ok(promise) = invoke_with(&command_name(name), Some(args)) else {
        return false;
    };
    let promise: &JsValue = promise.as_ref();
    let swallow =
        web_sys::window().and_then(|w| Reflect::get(&w, &JsValue::from_str("Boolean")).ok());
    let catch = Reflect::get(promise, &JsValue::from_str("catch"))
        .ok()
        .and_then(|c| c.dyn_into::<Function>().ok());
    if let (Some(swallow), Some(catch)) = (swallow, catch) {
        let list = Array::new();
        list.push(&swallow);
        let _handled = Reflect::apply(&catch, promise, &list);
    }
    true
}

/// 测量页的无参回调式命令入口，返回 window.__TAURI__.core.invoke(cmd) 的 Promise。
#[cfg(any(test, feature = "replay"))]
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

#[inline(never)]
fn listen_with_boxed(
    event: &str,
    options: Option<JsValue>,
    mut on_payload: Box<dyn FnMut(JsValue)>,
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

/// 按本窗口目标订阅，回调接收原始 event.payload；无窗口 label 时使用默认目标。
pub fn listen_raw(
    event: &str,
    on_payload: impl FnMut(JsValue) + 'static,
) -> Result<Promise, BridgeError> {
    if !has_tauri() {
        return Err(BridgeError::NoHost);
    }
    listen_with_boxed(event, own_target_options(), Box::new(on_payload))
        .map_err(|e| BridgeError::Rejected(js_error_text(&e)))
}

/// 只收本窗口的事件，载荷按 `T` 反序列化；形状不符的载荷丢弃并记一条日志。
pub fn listen_event<T: DeserializeOwned + 'static>(
    event: &'static str,
    mut on_value: impl FnMut(T) + 'static,
) -> Result<Promise, BridgeError> {
    listen_raw(event, move |payload| match decode_value::<T>(&payload) {
        Ok(value) => on_value(value),
        Err(err) => dev_warn!("[hm-ui] 事件 {event} 载荷不符：{err}"),
    })
}

/// 同 [`listen_event`]，载荷用树上读取器 `decode` 解（同 [`decode_value`] 先经 JSON 文本解析成树）。
pub(crate) fn listen_event_with<T: 'static>(
    event: &'static str,
    decode: fn(&Value) -> Result<T, serde_json::Error>,
    mut on_value: impl FnMut(T) + 'static,
) -> Result<Promise, BridgeError> {
    listen_raw(event, move |payload| {
        let value = serde_json::from_str::<Value>(&reply_text(&payload))
            .and_then(|tree| decode(&tree))
            .map_err(|e| BridgeError::Decode(e.to_string()));
        match value {
            Ok(value) => on_value(value),
            Err(err) => dev_warn!("[hm-ui] 事件 {event} 载荷不符：{err}"),
        }
    })
}

/// JS 值 → `T`（经 JSON 文本，同 [`cmd`] 走 [`ObjDe`] 后端）。
pub fn decode_value<T: DeserializeOwned>(value: &JsValue) -> Result<T, BridgeError> {
    decode_text(&reply_text(value))
}

/* ───────────────────────── 状态流 ───────────────────────── */

/// 状态通道名来自 hm_contract::ipc::events，与宿主发送端共用。
pub const STATE_CHANNEL: &str = events::STATE;
/// 低频分片通道。
pub const STATE_SHARD_CHANNEL: &str = events::STATE_SHARD;
/// 字典通道。
pub const I18N_CHANNEL: &str = events::I18N;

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

/// 三条流共用的收件处：解析好的消息交给调用方的回调（回调重入时丢这一条，绝不 panic）。
type FrameSink = Rc<RefCell<Box<dyn FnMut(FrameMsg)>>>;

fn deliver(sink: &FrameSink, msg: FrameMsg) {
    match sink.try_borrow_mut() {
        Ok(mut cb) => cb(msg),
        Err(_) => dev_warn!("[hm-ui] 状态流回调重入，丢弃一条"),
    }
}

fn frame_listener(
    event: &'static str,
    wrap: fn(Value) -> FrameMsg,
    sink: FrameSink,
) -> Result<Promise, BridgeError> {
    listen_raw(event, move |payload| {
        let Some(text) = json_text(&payload) else {
            return;
        };
        match serde_json::from_str::<Value>(&text) {
            Ok(value) => deliver(&sink, wrap(value)),
            Err(err) => dev_warn!("[hm-ui] {event} 载荷解析失败：{err}"),
        }
    })
}

/// 状态流实际走的传输（日志 / 报告用）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameTransport {
    /// 每窗 `tauri::ipc::Channel`（`subscribe-state-stream`）
    Channel,
    /// 回落：`event.listen("state" | "state-shard" | "i18n")`（替身宿主没有 `core.Channel`、订阅被拒）
    Events,
}

/// Channel 消息转为字节，接受 ArrayBuffer、字节视图（typed array /
/// DataView）、数字数组（IPC 退到 postMessage 时 `Vec<u8>` 被写成数组）；认不出 / 数组里有非字节值返回 `None`。
fn message_bytes(msg: &JsValue) -> Option<Vec<u8>> {
    if let Some(buf) = msg.dyn_ref::<js_sys::ArrayBuffer>() {
        return Some(js_sys::Uint8Array::new(buf).to_vec());
    }
    if let Some(view) = msg.dyn_ref::<js_sys::Uint8Array>() {
        return Some(view.to_vec());
    }
    if js_sys::ArrayBuffer::is_view(msg) {
        let num = |key: &str| {
            Reflect::get(msg, &JsValue::from_str(key))
                .ok()
                .and_then(|v| v.as_f64())
        };
        let buffer = Reflect::get(msg, &JsValue::from_str("buffer")).ok()?;
        let offset = num("byteOffset")? as u32;
        let len = num("byteLength")? as u32;
        return Some(
            js_sys::Uint8Array::new_with_byte_offset_and_length(&buffer, offset, len).to_vec(),
        );
    }
    if Array::is_array(msg) {
        let arr: Array = msg.clone().unchecked_into();
        return (0..arr.length())
            .map(|i| byte_of(arr.get(i).as_f64()?))
            .collect();
    }
    None
}

/// 数字 → 字节（0–255 的整数；其余视为坏帧）。
fn byte_of(n: f64) -> Option<u8> {
    (n.fract() == 0.0 && (0.0..=255.0).contains(&n)).then_some(n as u8)
}

/// 一条 Channel 字节消息 → [`FrameMsg`]（1 字节流标签 + 与事件载荷逐字节相同的 JSON，
/// `hm_contract::ipc::decode_stream_message`）。空消息 / 未知标签 / 坏 JSON 返回 `None`（整条丢弃）。
///
/// 先 `str::from_utf8` 再 `from_str`，不用 `from_slice`：wasm 里 JSON 文本解析只留 `StrRead` 一份
/// （call、事件回落与回包都走 from_str），避免再单态化 SliceRead 文本解析器。
/// SliceRead 对字符串中的非法 UTF-8 同样报错；
/// 字符串外的非 ASCII 字节在 JSON 里本来就是语法错，所以「整段是合法 UTF-8」正是 `from_slice` 能成功的前提；
/// 合法 UTF-8 上两种读法逐字节同解（单测 `frame_bytes_decode_same_as_from_slice`）。
pub fn decode_frame_bytes(bytes: &[u8]) -> Option<FrameMsg> {
    let (kind, body) = decode_stream_message(bytes)?;
    let value = serde_json::from_str::<Value>(std::str::from_utf8(body).ok()?).ok()?;
    Some(match kind {
        StreamKind::I18n => FrameMsg::I18n(value),
        StreamKind::Shard => FrameMsg::Shard(value),
        StreamKind::State => FrameMsg::State(value),
    })
}

/// 订阅回包可用时的订阅号：`{ ok: true, format: STATE_STREAM_FORMAT, sub }` 才算（失败信封 / 版本不认识都退回事件，`None`）。
fn channel_accepted(reply: &IpcReply<StateStreamSubscribed>) -> Option<u64> {
    match reply {
        IpcReply::Data(r) if r.ok && r.format == STATE_STREAM_FORMAT => Some(r.sub),
        _ => None,
    }
}

/// 状态流回执入参为 { sub, received, resync? }；resync=true 表示订阅丢过坏帧，请求整份重发，仅在
/// 请求时才携带；限速由 stream_ack.rs 管理，不读取 ok 回包。
const STATE_STREAM_ACK: &str = commands::STATE_STREAM_ACK;

/// 一条 Channel 订阅的回执接线：节流状态机（[`AckPacer`]）+ 尾包 / 心跳两只计时（`crate::timers`，原样 id）。
#[derive(Default)]
struct AckLink {
    pacer: AckPacer,
    tail: Option<Timer>,
    heartbeat: Option<Timer>,
}

impl AckLink {
    /// 停掉：此后不回执，两只计时清掉（旧订阅号不再出现）。
    fn halt(&mut self) {
        self.pacer.stop();
        for timer in [self.tail.take(), self.heartbeat.take()]
            .into_iter()
            .flatten()
        {
            timer.clear();
        }
    }
}

type AckCell = Rc<RefCell<AckLink>>;

thread_local! {
    /// 本页当前那条 Channel 订阅的回执。重新订阅时旧的就地停掉（宿主按窗口 label 替换订阅，旧订阅号的回执已无意义），
    /// 订阅失败 / 页面卸载时摘掉。
    static ACK_LIVE: RefCell<Option<AckCell>> = const { RefCell::new(None) };
    /// `pagehide` 只挂一次（页面生命期内常驻）。
    static ACK_UNLOAD_HOOKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// 发一次回执、不等回包：失败不重试、不报错，调试构建记一条（宿主收不到时靠下一次回执 / 心跳补上）。
fn send_ack(ack: Option<StreamAck>) {
    let Some(StreamAck {
        sub,
        received,
        resync,
    }) = ack
    else {
        return;
    };
    leptos::task::spawn_local(async move {
        let mut args = serde_json::json!({ "sub": sub, "received": received });
        if resync {
            args["resync"] = Value::Bool(true);
        }
        if let Err(err) = call(STATE_STREAM_ACK, args).await {
            if cfg!(debug_assertions) {
                dev_warn!("[hm-ui] {STATE_STREAM_ACK} 失败（不重试）：{err}");
            }
        }
    });
}

/// 尾包计时没挂着、又有未确认的：挂一只，到点（最后一条消息后 `stream_ack::ACK_TAIL_MS`）补回。挂着的不动——到点时按
/// 最新的最后一条判断，没到点就重挂（每条消息不重挂计时）。
fn arm_ack_tail(link: &AckCell, l: &mut AckLink, now: f64) {
    if l.tail.is_some() {
        return;
    }
    let Some(due) = l.pacer.tail_due() else {
        return;
    };
    let cb = {
        let link = Rc::clone(link);
        move || ack_tail(&link)
    };
    let delay = Duration::from_millis(stream_ack::delay_ms(due, now));
    l.tail = crate::timers::timeout(cb, delay);
}

fn ack_tail(link: &AckCell) {
    let now = js_sys::Date::now();
    let Ok(mut l) = link.try_borrow_mut() else {
        return;
    };
    l.tail = None;
    let ack = l.pacer.on_tail(now);
    // 计时挂着期间又来了消息：按新的最后一条再挂
    arm_ack_tail(link, &mut l, now);
    drop(l);
    send_ack(ack);
}

fn ack_heartbeat(link: &AckCell) {
    let now = js_sys::Date::now();
    let ack = link
        .try_borrow_mut()
        .ok()
        .and_then(|mut l| l.pacer.on_heartbeat(now));
    send_ack(ack);
}

/// Channel 上一条消息处理完了（`decoded` = 交给了合帧器；`false` = 作坏帧丢弃，记待请求重同步、由下一次回执带
/// `resync`）：计数 +1，按节流回执，有未确认的就挂尾包。
/// 在 `onmessage` 里调：不 panic（`try_borrow_mut`，计时 / 发命令失败都吞掉）。
fn ack_applied(link: &AckCell, decoded: bool) {
    let now = js_sys::Date::now();
    let Ok(mut l) = link.try_borrow_mut() else {
        return;
    };
    if decoded {
        l.pacer.note_decoded();
    } else {
        l.pacer.note_bad_frame();
    }
    let ack = l.pacer.on_applied(now);
    arm_ack_tail(link, &mut l, now);
    drop(l);
    send_ack(ack);
}

/// 订阅回包到了：按回包的 `sub` 起回执，挂心跳，回包前攒下的按节流补回。
fn ack_start(link: &AckCell, sub: u64) {
    let now = js_sys::Date::now();
    let Ok(mut l) = link.try_borrow_mut() else {
        return;
    };
    let ack = l.pacer.start(sub, now);
    if l.pacer.live() {
        let cb = {
            let link = Rc::clone(link);
            move || ack_heartbeat(&link)
        };
        l.heartbeat = crate::timers::interval(cb, Duration::from_millis(ACK_HEARTBEAT_MS));
        arm_ack_tail(link, &mut l, now);
    }
    drop(l);
    send_ack(ack);
}

fn halt_ack(link: &AckCell) {
    if let Ok(mut l) = link.try_borrow_mut() {
        l.halt();
    }
}

/// 这条订阅成为本页的当前订阅：旧订阅的回执就地停掉（计时清掉、旧订阅号不再回执，新订阅从 0 计数）；
/// 首次时挂 `pagehide`（页面卸载停回执、清计时；进往返缓存的页面还会回来，计时由浏览器冻结，不停）。
fn ack_take_over(link: &AckCell) {
    if let Some(old) = ACK_LIVE.with_borrow_mut(|live| live.replace(Rc::clone(link))) {
        halt_ack(&old);
    }
    if !ACK_UNLOAD_HOOKED.replace(true) {
        let _listener = leptos::prelude::window_event_listener_untyped("pagehide", |ev| {
            let persisted =
                Reflect::get(&ev, &JsValue::from_str("persisted")).is_ok_and(|p| p.is_truthy());
            if !persisted {
                if let Some(live) = ACK_LIVE.with_borrow_mut(Option::take) {
                    halt_ack(&live);
                }
            }
        });
    }
}

/// 订阅没成（回落事件）：这条的回执停掉、从当前订阅摘下。
fn ack_close(link: &AckCell) {
    halt_ack(link);
    ACK_LIVE.with_borrow_mut(|live| {
        if live.as_ref().is_some_and(|cur| Rc::ptr_eq(cur, link)) {
            *live = None;
        }
    });
}

/// 走每窗 Channel 订阅：`new __TAURI__.core.Channel()`，`onmessage` 按首字节分流，
/// `invoke('subscribe_state_stream', { onFrame, audience? })`（`audience` 见 [`subscribe_frames`]）。成功返回 `true`；
/// 没有 `core.Channel` / 订阅失败返回 `false`（Channel 回调就地停用，调用方改挂事件）。
///
/// 回执：每条消息处理完（交给合帧器，或作坏帧丢弃）计一条，按订阅回包的 `sub` 与 `stream_ack.rs` 的节流
/// 发 `state-stream-ack` 并挂 1 s 心跳；回包前到的消息照计、等回包再回。本订阅成为本页当前订阅时，旧订阅的回执停掉。
/// 坏帧（丢的可能是字典 / 分片）另记待请求重同步，下一次回执带 `resync: true` 请宿主整份重发（限速见 `stream_ack.rs`）。
///
/// `onmessage` 里**绝不能 panic 或抛 JS 异常**：tauri 的 JS Channel 先调回调再推进消息序号，抛出去序号停住，
/// 这扇窗此后的消息全部卡在重排缓冲里。解码失败一律丢帧（`message_bytes` / `decode_frame_bytes` 都返回
/// `Option`，收件处 `try_borrow_mut`）。
async fn subscribe_channel(sink: &FrameSink, audience: Option<&str>) -> bool {
    let Some(core) = tauri_namespace("core") else {
        return false;
    };
    let Some(ctor) = Reflect::get(&core, &JsValue::from_str("Channel"))
        .ok()
        .and_then(|c| c.dyn_into::<Function>().ok())
    else {
        return false;
    };
    let Ok(channel) = Reflect::construct(&ctor, &Array::new()) else {
        return false;
    };
    let active = Rc::new(std::cell::Cell::new(true));
    let ack: AckCell = Rc::default();
    let handler = {
        let sink = Rc::clone(sink);
        let active = Rc::clone(&active);
        let ack = Rc::clone(&ack);
        Closure::<dyn FnMut(JsValue)>::new(move |msg: JsValue| {
            if !active.get() {
                return;
            }
            let decoded = match message_bytes(&msg).as_deref().and_then(decode_frame_bytes) {
                Some(frame) => {
                    deliver(&sink, frame);
                    true
                }
                None => {
                    dev_warn!(
                        "[hm-ui] 状态流 Channel 收到坏帧，丢弃（随下一次回执请求整份重同步）"
                    );
                    false
                }
            };
            // 处理完才计（坏帧也算：宿主按条计在途，不计会让在途预算永久少一格）；坏帧另记待请求重同步
            ack_applied(&ack, decoded);
        })
    };
    if Reflect::set(&channel, &JsValue::from_str("onmessage"), handler.as_ref()).is_err() {
        return false;
    }
    // Channel 伴随页面整个生命周期（重载时新页面重新订阅，宿主按窗口 label 替换）
    handler.forget();
    let args = Object::new();
    if Reflect::set(&args, &JsValue::from_str("onFrame"), &channel).is_err() {
        active.set(false);
        return false;
    }
    if let Some(audience) = audience {
        // 声明失败不挡订阅：宿主按窗口 label 定受众（全量帧），合帧器的键集照样兜住
        if Reflect::set(
            &args,
            &JsValue::from_str("audience"),
            &JsValue::from_str(audience),
        )
        .is_err()
        {
            dev_warn!("[hm-ui] 状态流订阅没能声明受众，按全量收帧");
        }
    }
    let args: JsValue = args.into();
    ack_take_over(&ack);
    let reply = match invoke_with("subscribe_state_stream", Some(&args)) {
        Ok(promise) => promise_future(&promise).await,
        Err(err) => Err(JsValue::from_str(&err.to_string())),
    };
    // 同 `decode_value` 解 `IpcReply`（JSON 文本 → 树 → 解码），只是树上直接按变体试（[`ipc_reply_from_tree_with`]）、
    // 不经 `IpcReply` 手写的 `Deserialize`：那一路会给 `IpcResult` / `UiText` 多编一份 `serde_json` `&Value` 后端
    let sub = reply
        .ok()
        .and_then(|v| serde_json::from_str::<Value>(&reply_text(&v)).ok())
        .and_then(|tree| ipc_reply_from_tree_with(&tree, crate::tree_de::stream_subscribed).ok())
        .and_then(|r| channel_accepted(&r));
    match sub {
        Some(sub) => ack_start(&ack, sub),
        None => {
            active.set(false);
            ack_close(&ack);
        }
    }
    sub.is_some()
}

/// 订阅三条状态流，挂上后返回实际传输——调用方随后
/// 调 get-state，再发 renderer-ready；先建立订阅，避免快照与后续更新之间漏接消息。
///
/// `audience`：订阅 Channel 时向宿主声明的受众（`crate::state::Frame::AUDIENCE`）；`None` = 不声明，宿主按
/// 窗口 label 定受众。回落到事件时不起作用（全局事件没法按窗口给不同载荷）。
///
/// 先走每窗 Channel（原始字节 → [`decode_frame_bytes`]，不再过一遍 JS 对象）；没有 `core.Channel`
/// （冒烟替身场景设 `noChannel: true`）或订阅失败时回落 `event.listen`（载荷是 JS 对象，先 `JSON.stringify` 再
/// serde_json）。两条路径统一产出 FrameMsg。
pub async fn subscribe_frames(
    audience: Option<&str>,
    cb: impl FnMut(FrameMsg) + 'static,
) -> Result<FrameTransport, BridgeError> {
    let sink: FrameSink = Rc::new(RefCell::new(Box::new(cb)));
    if subscribe_channel(&sink, audience).await {
        return Ok(FrameTransport::Channel);
    }
    // 回落事件按 i18n → state-shard → state 的顺序登记。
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
    Ok(FrameTransport::Events)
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

/// 将宿主 JS 载荷转为 JSON 文本，供测量入口使用；序列化规则同 json_text。
#[cfg(any(test, feature = "replay"))]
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

/// [`fetch_text`] 的 async 版（无宿主的样例帧与回放帧，只在测量包里）。
#[cfg(any(test, feature = "replay"))]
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
/// Storage 特性。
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

/// 当前窗口的 `document`（窗口或文档取不到时为 `None`，各模块共用这一份）。
pub(crate) fn document() -> Option<web_sys::Document> {
    web_sys::window()?.document()
}

/// 调 DOM 对象上的方法（web-sys 没开对应特性的少数 API：`scrollIntoView({block})`、`matchMedia`）。
pub fn call_js_method(target: &JsValue, method: &str, args: &Array) -> Result<JsValue, JsValue> {
    let func: Function = Reflect::get(target, &JsValue::from_str(method))?.dyn_into()?;
    Reflect::apply(&func, target, args)
}

/// 读 JS 对象的属性（web-sys 没开对应特性的少数 API）；目标不是对象 / 取值抛异常为 `None`。
pub fn js_prop(target: &JsValue, key: &str) -> Option<JsValue> {
    Reflect::get(target, &JsValue::from_str(key)).ok()
}

/// `navigator.clipboard.writeText(text)`（web-sys 没开 Clipboard 特性，经 Reflect）；剪贴板不可用或被拒为 `false`。
pub async fn write_clipboard(text: &str) -> bool {
    let clipboard = web_sys::window()
        .and_then(|w| js_prop(&w, "navigator"))
        .filter(JsValue::is_object)
        .and_then(|n| js_prop(&n, "clipboard"))
        .filter(JsValue::is_object);
    let Some(clipboard) = clipboard else {
        return false;
    };
    let promise = call_js_method(
        &clipboard,
        "writeText",
        &Array::of1(&JsValue::from_str(text)),
    )
    .ok()
    .and_then(|p| p.dyn_into::<Promise>().ok());
    match promise {
        Some(p) => promise_future(&p).await.is_ok(),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hm_contract::ipc::IpcErrorCode;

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

    /// 回包解码失败按命令名限流——同一命令（两种写法算一个）只落第一次，日志通道自己不报。
    #[test]
    fn decode_failures_are_reported_once_per_command() {
        let mut seen = HashSet::new();
        assert!(first_decode_failure(&mut seen, "get-card-details"));
        assert!(
            !first_decode_failure(&mut seen, "get_card_details"),
            "同一命令只落一次"
        );
        assert!(
            first_decode_failure(&mut seen, "get-deck-stats"),
            "别的命令照落"
        );
        assert!(
            !first_decode_failure(&mut seen, "renderer-log"),
            "日志通道不报，防循环"
        );
    }

    #[test]
    fn channel_frames_decode_by_tag() {
        assert_eq!(
            decode_frame_bytes(br#"s{"seq":3}"#),
            Some(FrameMsg::State(serde_json::json!({ "seq": 3 })))
        );
        assert_eq!(
            decode_frame_bytes(br#"h{"cloud":null}"#),
            Some(FrameMsg::Shard(serde_json::json!({ "cloud": null })))
        );
        assert_eq!(
            decode_frame_bytes(br#"i{"a.b":"c"}"#),
            Some(FrameMsg::I18n(serde_json::json!({ "a.b": "c" })))
        );
        assert_eq!(decode_frame_bytes(b""), None, "空消息");
        assert_eq!(decode_frame_bytes(br#"x{"seq":3}"#), None, "未知标签");
        assert_eq!(decode_frame_bytes(b"s{not json"), None, "坏 JSON");
    }

    /// [`decode_frame_bytes`] 由 `from_slice` 改为 `from_utf8` + `from_str` 后，成败与结果逐例同
    /// `from_slice`（合法 / 非法 UTF-8 在字符串内外、截断、代理对、BOM、尾随垃圾、整帧样例）。
    #[test]
    fn frame_bytes_decode_same_as_from_slice() {
        const SAMPLE: &[u8] = include_bytes!("../../hm-core/tests/fixtures/appstate.sample.json");
        let bodies: [&[u8]; 18] = [
            br#"{"seq":3}"#,
            "{\"name\":\"火球术 Fireball ☃ 😀\"}".as_bytes(),
            br#"{"e":"\u00e9\ud83d\ude00\n\t\"","n":[1,-2,3.5,1e3,-0.0,12345678901234567890]}"#,
            b"{\"s\":\"\xff\"}",
            b"{\"s\":\"\xc0\xaf\"}",
            b"{\"s\":\"\xed\xa0\x80\"}",
            b"{\"s\":\"\xe4\xb8\"}",
            b"\xff",
            b"{}\xff",
            b"\xef\xbb\xbf{}",
            b" {\"a\":null} \n",
            b"{\"a\":1} x",
            b"[1e400]",
            b"\"\\ud800\"",
            b"",
            b"null",
            b"{\"a\":",
            SAMPLE,
        ];
        for body in bodies {
            let mut msg = vec![b's'];
            msg.extend_from_slice(body);
            let want = serde_json::from_slice::<Value>(body)
                .ok()
                .map(FrameMsg::State);
            assert_eq!(
                decode_frame_bytes(&msg),
                want,
                "{:?}",
                String::from_utf8_lossy(body)
            );
        }
    }

    /// 订阅回包按 JSON 树判（同 `subscribe_channel`）：`ok` + 认识的 `format` 才走 Channel，订阅号读契约的 `sub`；缺 `sub`
    /// 或 `sub` 形状不对整条回包不认，退回事件。
    #[test]
    fn channel_reply_needs_ok_and_known_format() {
        let accepted = |tree: &Value| {
            let reply = ipc_reply_from_tree_with(tree, crate::tree_de::stream_subscribed);
            assert_eq!(
                reply,
                ipc_reply_from_tree::<StateStreamSubscribed>(tree),
                "{tree}"
            );
            reply.ok().and_then(|r| channel_accepted(&r))
        };
        let no_sub = serde_json::json!({ "ok": true, "format": STATE_STREAM_FORMAT });
        assert_eq!(accepted(&no_sub), None);
        let with_sub = serde_json::json!({ "ok": true, "format": STATE_STREAM_FORMAT, "sub": 5 });
        assert_eq!(accepted(&with_sub), Some(5));
        for bad_sub in [serde_json::json!("3"), serde_json::json!(-1), Value::Null] {
            let reply =
                serde_json::json!({ "ok": true, "format": STATE_STREAM_FORMAT, "sub": bad_sub });
            assert_eq!(accepted(&reply), None, "{reply}");
        }
        let future_format =
            serde_json::json!({ "ok": true, "format": STATE_STREAM_FORMAT + 1, "sub": 5 });
        assert_eq!(accepted(&future_format), None);
        assert_eq!(
            accepted(&serde_json::json!({ "ok": false, "error": "forbidden" })),
            None
        );
        assert_eq!(
            channel_accepted(&IpcReply::failed(IpcErrorCode::Forbidden)),
            None
        );
    }

    #[test]
    fn number_array_bytes_must_be_integers_in_range() {
        assert_eq!(byte_of(0.0), Some(0));
        assert_eq!(byte_of(115.0), Some(b's'));
        assert_eq!(byte_of(255.0), Some(255));
        assert_eq!(byte_of(256.0), None);
        assert_eq!(byte_of(-1.0), None);
        assert_eq!(byte_of(1.5), None);
    }

    #[test]
    fn oneshot_delivers_value_and_reports_drop() {
        let mut cx = Context::from_waker(Waker::noop());

        let (tx, mut rx) = oneshot::<u8>();
        assert_eq!(Pin::new(&mut rx).poll(&mut cx), Poll::Pending);
        tx.send(7);
        assert_eq!(Pin::new(&mut rx).poll(&mut cx), Poll::Ready(Some(7)));

        let (tx, mut rx) = oneshot::<u8>();
        drop(tx);
        assert_eq!(Pin::new(&mut rx).poll(&mut cx), Poll::Ready(None));
    }

    /// 回包经 Value 树解码与直接 from_str::<T> 结果相同，覆盖整帧样例与信封；
    /// 坏 JSON / 形状不符都归到 `Decode`。
    #[test]
    fn decode_text_goes_through_value_with_same_result() {
        use hm_contract::types::AppState;
        const SAMPLE: &str = include_str!("../../hm-core/tests/fixtures/appstate.sample.json");
        let via_value: AppState = decode_text(SAMPLE).expect("样例整帧");
        let direct: AppState = serde_json::from_str(SAMPLE).expect("样例整帧");
        assert_eq!(via_value, direct);

        for reply in [
            r#"{"ok":true,"format":1,"sub":1}"#,
            r#"{"ok":false,"error":"forbidden"}"#,
        ] {
            let via_value: IpcReply<StateStreamSubscribed> = decode_text(reply).expect("回包");
            let direct: IpcReply<StateStreamSubscribed> =
                serde_json::from_str(reply).expect("回包");
            assert_eq!(via_value, direct, "{reply}");
            // `cmd` = `call`（回包解析成树）+ `decode_reply`：成功路径与 `decode_text` 同结果
            let tree: Value = serde_json::from_str(reply).expect("回包");
            assert_eq!(decode_reply("get-state", &tree), Ok(direct), "{reply}");
        }
        assert_eq!(decode_text::<()>("null"), Ok(()));
        assert!(matches!(
            decode_text::<StateStreamSubscribed>("{\"ok\":"),
            Err(BridgeError::Decode(_))
        ));
        assert!(matches!(
            decode_text::<StateStreamSubscribed>("[1]"),
            Err(BridgeError::Decode(_))
        ));
    }

    /// [`decode_ipc_reply`] 不经 `IpcReply` 的手写 `Deserialize`（那一路先把回包树深拷贝一份），
    /// 成败、变体、报错文本与它逐例相同（输入形状同 hm-contract `ipc_reply_deserialize_matches_derived_untagged`）。
    #[test]
    fn ipc_reply_from_tree_matches_the_contract_impl() {
        fn same<T>(input: &str)
        where
            T: DeserializeOwned + PartialEq + fmt::Debug,
        {
            use serde::Deserialize;

            let tree: Value = serde_json::from_str(input).expect("合法 JSON");
            let ours = ipc_reply_from_tree::<T>(&tree).map_err(str::to_owned);
            let theirs = IpcReply::<T>::deserialize(&tree).map_err(|e| e.to_string());
            assert_eq!(ours, theirs, "{input} as {}", std::any::type_name::<T>());
        }
        for input in [
            r#"{"ok":true,"format":1,"sub":3}"#,
            r#"{"ok":true,"format":1}"#,
            r#"{"ok":false,"error":"forbidden"}"#,
            r#"{"ok":true,"error":null}"#,
            r#"{"ok":false}"#,
            r#"{"error":"x"}"#,
            "{}",
            "null",
            "[]",
            "[1,2]",
            "42",
            "1.5",
            r#""text""#,
            "true",
        ] {
            same::<StateStreamSubscribed>(input);
            same::<()>(input);
            same::<Option<String>>(input);
            same::<Vec<i64>>(input);
            same::<bool>(input);
            same::<Value>(input);
            // 悬浮层包改走树上解码的四个回包类型（`set-setting` / `deck-lib-list` / `bg-pin` /
            // `get-card-details`）
            same::<hm_contract::ipc::IpcApplied>(input);
            same::<Vec<hm_contract::types::SavedDeck>>(input);
            same::<hm_contract::bg_panel::BgPinReply>(input);
            same::<Option<hm_contract::types::CardDetailVM>>(input);
        }
        // 上面四个类型的真实形状（成功 / 部分生效 / 失败信封带短因）
        for input in [
            r#"{"ok":true,"error":null,"applyErrors":["hotkeys"]}"#,
            r#"{"ok":false,"error":"invalid","reason":{"key":"err.kind.other"}}"#,
            r#"{"ok":true,"pins":{}}"#,
            r#"{"ok":true,"pins":{"minions":["BG_1"]},"unknownCount":2}"#,
            r#"[{"id":"d1","name":"Deck","code":"AAECAf0E","tags":[],"notes":"","createdAt":1,"updatedAt":2,"source":"import"}]"#,
        ] {
            same::<hm_contract::ipc::IpcApplied>(input);
            same::<hm_contract::bg_panel::BgPinReply>(input);
            same::<Option<hm_contract::types::CardDetailVM>>(input);
            same::<Vec<hm_contract::types::SavedDeck>>(input);
        }
        // 两类成功形状——`get-card-details` 的 `CardDetailVM` 对象
        // 与非空的 `Vec<SavedDeck>`。由真值序列化而来，形状与宿主写出的一致
        {
            use hm_contract::types::{CardDetailVM, CardLiteVM, DynamicRelatedVM, SavedDeck};
            let lite = |id: &str| CardLiteVM {
                card_id: id.to_owned(),
                name: format!("N{id}"),
                cost: 3,
                card_type: Some("MINION".to_owned()),
                rarity: Some("RARE".to_owned()),
                attack: Some(2),
                health: Some(4),
                mechanics: Some(vec!["TAUNT".to_owned()]),
                ..CardLiteVM::default()
            };
            let detail = CardDetailVM {
                card: Some(lite("A")),
                parents: vec![lite("P")],
                related: vec![lite("R1"), lite("R2")],
                dynamic: Some(DynamicRelatedVM {
                    cards: vec![lite("D")],
                    unknown_count: Some(2),
                    ..DynamicRelatedVM::default()
                }),
                ..CardDetailVM::default()
            };
            let first = SavedDeck {
                id: "d1".to_owned(),
                name: "Deck".to_owned(),
                code: "AAECAf0E".to_owned(),
                klass: Some("MAGE".to_owned()),
                tags: vec!["ladder".to_owned()],
                notes: "n".to_owned(),
                created_at: 1,
                updated_at: 2,
            };
            let decks = vec![
                first,
                SavedDeck {
                    id: "d2".to_owned(),
                    ..SavedDeck::default()
                },
            ];
            let detail_json = serde_json::to_string(&detail).expect("序列化");
            let decks_json = serde_json::to_string(&decks).expect("序列化");
            for input in [detail_json.as_str(), decks_json.as_str()] {
                same::<hm_contract::ipc::IpcApplied>(input);
                same::<hm_contract::bg_panel::BgPinReply>(input);
                same::<Option<CardDetailVM>>(input);
                same::<Vec<SavedDeck>>(input);
            }
            // 对拍不是两边一起失败：成功形状确实落 Data，取值与原值相同
            let tree: Value = serde_json::from_str(&detail_json).expect("JSON");
            assert_eq!(
                ipc_reply_from_tree::<Option<CardDetailVM>>(&tree),
                Ok(IpcReply::Data(Some(detail)))
            );
            let tree: Value = serde_json::from_str(&decks_json).expect("JSON");
            assert_eq!(
                ipc_reply_from_tree::<Vec<SavedDeck>>(&tree),
                Ok(IpcReply::Data(decks))
            );
        }
        let tree: Value =
            serde_json::from_str(r#"{"ok":false,"error":"forbidden"}"#).expect("JSON");
        assert_eq!(
            ipc_reply_from_tree::<StateStreamSubscribed>(&tree),
            Ok(IpcReply::failed(IpcErrorCode::Forbidden)),
            "失败信封落 Failed"
        );
    }
}
