//! 宿主桥（台账 §4.3 推荐第 4 条）：仍经 `window.__TAURI__.core.invoke` / `event.listen`
//! （`tauri.conf.json` 的 `app.withGlobalTauri: true` 已注入），不依赖 `tauri-sys`。审阅工具 D2 与
//! cascade-smoke 的 `tauri-mock.js` 替的正是这个全局对象，所以两套替身可原样驱动 WASM 页面，
//! 做 TS 构建 ↔ WASM 构建的截图对拍。无宿主时读内置样例帧（同源静态文件）。
//!
//! 命令名 = 通道名 kebab → snake（`get-state` → `get_state`，同 TS `ipcCommandName`）。
//!
//! 依赖白名单里没有 wasm-bindgen-futures，所以 Promise 走回调（[`on_settle`]），不写 `.await`。
//! 批 1 建议补上它（Leptos 本来就把它拉进依赖树，零体积成本），桥改成 `async fn`。

use std::cell::RefCell;
use std::rc::Rc;

use js_sys::{Array, Function, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

type Settle = Box<dyn FnOnce(Result<JsValue, JsValue>)>;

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

fn call_method(ns: &str, method: &str, args: &Array) -> Result<JsValue, JsValue> {
    let obj = tauri_namespace(ns).ok_or_else(|| JsValue::from_str("window.__TAURI__ 不可用"))?;
    let func: Function = Reflect::get(&obj, &JsValue::from_str(method))?.dyn_into()?;
    Reflect::apply(&func, &obj, args)
}

/// `window.__TAURI__.core.invoke(cmd)`（PoC 只用到无参命令）。
pub fn invoke(cmd: &str) -> Result<Promise, JsValue> {
    let args = Array::new();
    args.push(&JsValue::from_str(cmd));
    call_method("core", "invoke", &args)?.dyn_into::<Promise>()
}

/// `window.__TAURI__.event.listen(event, handler)`，回调收到 `event.payload`。
/// 订阅伴随页面整个生命周期（PoC 不退订），回调闭包交给 JS GC。
pub fn listen(
    event: &str,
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
    let promise = call_method("event", "listen", &args)?.dyn_into::<Promise>()?;
    handler.forget();
    Ok(promise)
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
    // 两个回调只会有一个被调用；另一个随页面常驻（启动期一次性调用，数量有限）
    on_ok.forget();
    on_err.forget();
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

/// 宿主载荷（JS 对象）→ JSON 文本，再交给 `serde_json`。现在的 Tauri 事件载荷已是 JS 对象；
/// 台账 §4.3 计划把状态流改成每窗 `tauri::ipc::Channel` 传原始字节，届时直接 `from_slice`，省掉这一步。
pub fn to_json_text(value: &JsValue) -> Option<String> {
    js_sys::JSON::stringify(value).ok().map(String::from)
}
