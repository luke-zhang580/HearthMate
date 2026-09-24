//! 帧驱动与打点（台账 §5.1 批 4「帧应用耗时 p95 ≤ 2 ms ⚑」的实测工具）。
//!
//! 每 `interval` 毫秒（缺省 16）驱动一帧：
//!   1. `performance.now()` 记 t0；
//!   2. `apply()`：把下一帧写进信号（`json` 模式先 `serde_json::from_str` 整帧）；
//!   3. 向 `MessageChannel` 投一条消息。Leptos 的渲染副作用在微任务里跑，消息回调是下一个宏任务，
//!      所以回调开头的 t1 已包含本帧全部 DOM 写入（**帧应用耗时** = t1 − t0）；
//!   4. 回调里再读一次 `body.offsetHeight` 强制样式 / 布局，t2 − t1 记为**布局耗时**（单列，不混进应用耗时）；
//!   5. `prepare()` 在计时窗口之外生成下一帧（改数据、`json` 模式的序列化）。
//!
//! 结果写进隐藏节点 `#hm-perf`（`data-state` = off / waiting / warmup / running / done，统计值在 data-*
//! 与 textContent 的 JSON 里）并打到 console，供 CDP / playwright 读取（`tools/measure.mjs`）。

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use leptos::prelude::{set_interval_with_handle, IntervalHandle};
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

use crate::boot::{Params, Ready};

/// 页面提供的两段帧逻辑。
pub struct FrameHooks {
    /// 计时窗口外：生成下一帧
    pub prepare: Box<dyn FnMut()>,
    /// 计时窗口内：把帧写进界面
    pub apply: Box<dyn FnMut()>,
}

struct Driver {
    page: &'static str,
    mode: &'static str,
    frames: u32,
    warmup: u32,
    interval_ms: u32,
    ready: Rc<Ready>,
    hooks: RefCell<FrameHooks>,
    perf: web_sys::Performance,
    /// 投递端（每帧 postMessage）
    port: web_sys::MessagePort,
    /// 接收端：挂着 onmessage，这里只持有引用，保证它与投递端同寿
    receiver: web_sys::MessagePort,
    node: web_sys::HtmlElement,
    primed: Cell<bool>,
    pending: Cell<bool>,
    done: Cell<bool>,
    seen: Cell<u32>,
    t0: Cell<f64>,
    started_at: Cell<f64>,
    apply_ms: RefCell<Vec<f64>>,
    layout_ms: RefCell<Vec<f64>>,
    interval: Cell<Option<IntervalHandle>>,
}

/// 结果节点 `<div id="hm-perf" hidden>`，直接挂在 body 上（不进 Leptos 视图，免得打点本身成为被测对象）。
fn perf_node() -> Option<web_sys::HtmlElement> {
    let doc = web_sys::window()?.document()?;
    let node = doc
        .create_element("div")
        .ok()?
        .dyn_into::<web_sys::HtmlElement>()
        .ok()?;
    node.set_id("hm-perf");
    node.set_hidden(true);
    doc.body()?.append_child(&node).ok()?;
    Some(node)
}

fn set_data(node: &web_sys::HtmlElement, key: &str, value: &str) {
    if let Err(err) = node.set_attribute(key, value) {
        leptos::logging::warn!("[hm-ui] 写 #hm-perf {key} 失败：{err:?}");
    }
}

/// 启动帧驱动。`frames == 0` 时只写 `data-state="off"`（静态页，截图对拍用）。
pub fn start(params: &Params, ready: Rc<Ready>, hooks: FrameHooks) {
    let Some(node) = perf_node() else {
        leptos::logging::warn!("[hm-ui] 建不出 #hm-perf 节点，帧驱动不启动");
        return;
    };
    set_data(&node, "data-page", params.page.as_str());
    set_data(&node, "data-mode", params.mode.as_str());
    if params.frames == 0 {
        set_data(&node, "data-state", "off");
        return;
    }
    let Some(perf) = web_sys::window().and_then(|w| w.performance()) else {
        set_data(&node, "data-state", "error");
        return;
    };
    let channel = match web_sys::MessageChannel::new() {
        Ok(c) => c,
        Err(err) => {
            leptos::logging::warn!("[hm-ui] MessageChannel 不可用：{err:?}");
            set_data(&node, "data-state", "error");
            return;
        }
    };
    set_data(&node, "data-state", "waiting");
    let driver = Rc::new(Driver {
        page: params.page.as_str(),
        mode: params.mode.as_str(),
        frames: params.frames,
        warmup: params.warmup,
        interval_ms: params.interval_ms,
        ready,
        hooks: RefCell::new(hooks),
        perf,
        port: channel.port2(),
        receiver: channel.port1(),
        node,
        primed: Cell::new(false),
        pending: Cell::new(false),
        done: Cell::new(false),
        seen: Cell::new(0),
        t0: Cell::new(0.0),
        started_at: Cell::new(0.0),
        apply_ms: RefCell::new(Vec::with_capacity(params.frames as usize)),
        layout_ms: RefCell::new(Vec::with_capacity(params.frames as usize)),
        interval: Cell::new(None),
    });

    let on_message = {
        let driver = Rc::clone(&driver);
        Closure::<dyn FnMut(JsValue)>::new(move |_ev: JsValue| driver.on_message())
    };
    driver
        .receiver
        .set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    // 端口与回调伴随页面整个生命周期
    on_message.forget();

    let tick = {
        let driver = Rc::clone(&driver);
        move || driver.tick()
    };
    match set_interval_with_handle(tick, Duration::from_millis(u64::from(params.interval_ms))) {
        Ok(handle) => driver.interval.set(Some(handle)),
        Err(err) => {
            leptos::logging::warn!("[hm-ui] setInterval 失败：{err:?}");
            set_data(&driver.node, "data-state", "error");
        }
    }
}

impl Driver {
    fn tick(&self) {
        if self.done.get() || self.pending.get() {
            return;
        }
        if !self.ready.all() {
            set_data(&self.node, "data-wait", &self.ready.describe());
            return;
        }
        if !self.primed.get() {
            // 首个就绪拍：只生成第一帧，不计时
            self.primed.set(true);
            let _cleared = self.node.remove_attribute("data-wait");
            set_data(&self.node, "data-state", "warmup");
            let mut hooks = self.hooks.borrow_mut();
            (hooks.prepare)();
            return;
        }
        let t0 = self.perf.now();
        self.t0.set(t0);
        if self.seen.get() == self.warmup {
            // 第一个计入统计的帧：在 apply 之前翻成 running，外部 MutationObserver 按这个状态只数计入帧的 DOM 变更
            self.started_at.set(t0);
            set_data(&self.node, "data-state", "running");
        }
        {
            let mut hooks = self.hooks.borrow_mut();
            (hooks.apply)();
        }
        self.pending.set(true);
        if let Err(err) = self.port.post_message(&JsValue::from(0)) {
            leptos::logging::warn!("[hm-ui] postMessage 失败：{err:?}");
            self.pending.set(false);
        }
    }

    fn on_message(&self) {
        let t1 = self.perf.now();
        // 强制样式 / 布局：读一次几何
        let _height = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.body())
            .map(|b| b.offset_height());
        let t2 = self.perf.now();
        self.pending.set(false);
        let seen = self.seen.get() + 1;
        self.seen.set(seen);
        if seen > self.warmup {
            self.apply_ms.borrow_mut().push(t1 - self.t0.get());
            self.layout_ms.borrow_mut().push(t2 - t1);
        }
        let measured = self.apply_ms.borrow().len() as u32;
        if measured >= self.frames {
            self.finish(t2);
            return;
        }
        if measured > 0 && measured.is_multiple_of(60) {
            set_data(&self.node, "data-progress", &measured.to_string());
        }
        let mut hooks = self.hooks.borrow_mut();
        (hooks.prepare)();
    }

    fn finish(&self, now: f64) {
        self.done.set(true);
        if let Some(handle) = self.interval.take() {
            handle.clear();
        }
        let apply = Stats::of(&self.apply_ms.borrow());
        let layout = Stats::of(&self.layout_ms.borrow());
        let wall = now - self.started_at.get();
        let summary = serde_json::json!({
            "page": self.page,
            "mode": self.mode,
            "frames": apply.count,
            "warmup": self.warmup,
            "intervalMs": self.interval_ms,
            "wallMs": round3(wall),
            "applyMs": apply.to_json(),
            "layoutMs": layout.to_json(),
        });
        let text = summary.to_string();
        let node = &self.node;
        set_data(node, "data-frames", &apply.count.to_string());
        set_data(node, "data-avg-ms", &format!("{:.3}", apply.avg));
        set_data(node, "data-p50-ms", &format!("{:.3}", apply.p50));
        set_data(node, "data-p95-ms", &format!("{:.3}", apply.p95));
        set_data(node, "data-max-ms", &format!("{:.3}", apply.max));
        set_data(node, "data-layout-avg-ms", &format!("{:.3}", layout.avg));
        set_data(node, "data-layout-max-ms", &format!("{:.3}", layout.max));
        node.set_text_content(Some(&text));
        set_data(node, "data-state", "done");
        leptos::logging::log!("[hm-ui perf] {text}");
    }
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// 样本统计（毫秒）。
struct Stats {
    count: usize,
    avg: f64,
    p50: f64,
    p95: f64,
    max: f64,
}

impl Stats {
    fn of(samples: &[f64]) -> Self {
        if samples.is_empty() {
            return Self {
                count: 0,
                avg: 0.0,
                p50: 0.0,
                p95: 0.0,
                max: 0.0,
            };
        }
        let mut sorted = samples.to_vec();
        sorted.sort_by(f64::total_cmp);
        let pick = |q: f64| {
            let idx = ((sorted.len() - 1) as f64 * q).round() as usize;
            sorted[idx.min(sorted.len() - 1)]
        };
        Self {
            count: samples.len(),
            avg: samples.iter().sum::<f64>() / samples.len() as f64,
            p50: pick(0.5),
            p95: pick(0.95),
            max: sorted[sorted.len() - 1],
        }
    }

    fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "avg": round3(self.avg),
            "p50": round3(self.p50),
            "p95": round3(self.p95),
            "max": round3(self.max),
        })
    }
}
